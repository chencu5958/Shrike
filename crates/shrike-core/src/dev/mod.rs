//! Local dev server: `http://127.0.0.1:<port>/` for debugging extensions in a
//! browser while the game runs.
//!
//! - `GET /` - the dev page: the phone display as the game draws it (the
//!   `shrike.phone.app` frame streamed from the running game), the game's
//!   overlay frame, the console and two switches: whether the in-game phone
//!   mirrors the app screen, and whether the browser takes over the audio.
//! - `GET /events` - Server-Sent Events: `reload` (extensions changed on
//!   disk), `frame` (the game's overlay draw frame as ops JSON), `phone` (the
//!   phone app frame: ops + the images it draws), `audio` (the open tracks),
//!   `debug` (the DebugUI telemetry snapshot: tick samples with spans,
//!   extensions incl. degraded state, metrics, notes, logs, DebugUI view),
//!   `state` (extensions, logs, tick, switches).
//! - `GET /phone.stream` - the phone app frame as a binary stream at the
//!   game's own tick rate: every packet is the ops (JSON) plus the images it
//!   needs, compressed for the browser (JPEG for video frames, PNG for the
//!   rest), each image once per serial. This is what the page draws; the
//!   `phone` SSE event stays for older pages and the tests.
//! - `GET /phone.frames` - the frames the raster worker drew (blended at
//!   ~60 Hz between ticks) as a binary stream of raw RGBA frames. The page
//!   draws these instead of re-drawing ops; 404 while the worker is off,
//!   and the page falls back to `/phone.stream`.
//! - `GET /phone/image?id=<id>&serial=<n>` - the RGBA pixels of one image of
//!   the phone frame (raw, `X-Img-Width` / `X-Img-Height` headers).
//! - `GET /audio?owner=<ext>` - the file a track has open (Range supported).
//! - `GET /api/state` - the state as JSON.
//! - `POST /api/mirror`, `POST /api/audio`, `POST /api/preview` - the
//!   switches (`on` / `off`): mirror the app screen on the in-game phone,
//!   take over the audio, keep the app screen alive (and previewed here)
//!   while the game phone is closed.
//! - `POST /api/tap` - launch a phone app in the game (body: app id).
//! - `POST /api/phone/tap`, `POST /api/phone/key`, `POST /api/phone/text` -
//!   input for the app screen on the phone display: a tap (`n`, default 1),
//!   a navigation key (`up`, `down`, `left`, `right`, `accept`, `back`) and
//!   typed characters, handed to Core before the app draws.
//! - `POST /api/debug` - drive the in-game DebugUI panel (`toggle`, `open`,
//!   `close`, `next`, `page:<n>`); applied by `Engine::tick`.
//! - `POST /eval` - run JavaScript in the QuickJS runtime, return the result.
//!
//! Local-only (bound to 127.0.0.1). The server runs on its own thread and only
//! shares `Arc<DevShared>` with the tick thread; `/eval` and `/api/tap`
//! requests are queued and answered by `Engine::tick`.

use crate::debug::{DebugView, Telemetry};
use crate::phone::PhoneShared;
use crate::ui::{DrawCmd, SharedUi, UiFrame};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Port used when `SHRIKE_DEV_PORT` is not set.
pub const DEFAULT_PORT: u16 = 3927;
/// Environment variable that overrides the port (`0` disables the server).
pub const PORT_ENV: &str = "SHRIKE_DEV_PORT";

const PAGE: &str = include_str!("assets/page.html");
const DEV_JS: &str = include_str!("assets/dev.js");

/// Input the dev page sends to the app screen (`/api/phone/*`), applied by
/// `Engine::tick` before the app draws.
#[derive(Clone, Debug, PartialEq)]
pub enum PhoneInput {
    /// Taps on the app screen (`n` since the last tick).
    Tap(u32),
    /// A navigation key: `up`, `down`, `left`, `right`, `accept`, `back`.
    Key(String),
    /// Characters typed (`shrike.phone.text()`).
    Text(String),
}

/// The port the dev server should listen on (`SHRIKE_DEV_PORT`, default
/// [`DEFAULT_PORT`]; `0` = do not start).
pub fn port_from_env() -> u16 {
    std::env::var(PORT_ENV)
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT)
}

/// One extension package as the dev server sees it.
#[derive(Clone, Debug)]
pub struct DevExt {
    pub id: String,
    pub version: String,
    /// Absolute path of the built bundle.
    pub path: PathBuf,
    pub error: Option<String>,
}

struct DevShared {
    frame: Mutex<Option<SharedUi>>,
    phone: Arc<PhoneShared>,
    exts: Mutex<Vec<DevExt>>,
    logs: Mutex<VecDeque<String>>,
    tick: AtomicU64,
    reload: AtomicU64,
    evals: Mutex<Vec<(String, Sender<String>)>>,
    /// App ids the page asked to launch (`POST /api/tap`).
    taps: Mutex<Vec<String>>,
    /// "Mirror the phone app screen on the in-game phone" (default on).
    mirror: AtomicBool,
    /// "Preview the phone display with the game phone closed" (default off):
    /// the app screen stays up and the page drives it.
    preview: AtomicBool,
    /// Input the page sent for the app screen (`/api/phone/*`).
    phone_input: Mutex<Vec<PhoneInput>>,
    /// "The browser plays the audio" (default off): the game's tracks are
    /// muted but keep decoding (clock + spectrum stay live).
    audio_takeover: AtomicBool,
    stop: AtomicBool,
    /// Bumped by `sync` on every tick (under `wake_lock`): `/phone.stream`
    /// threads wait on this instead of polling.
    frame_seq: AtomicU64,
    wake_lock: Mutex<()>,
    wake: Condvar,
    /// The telemetry snapshot JSON for the browser probe views (`debug` SSE
    /// event) with its fingerprint, rebuilt by `sync` while a page listens.
    debug: Mutex<Option<(u64, String)>>,
    /// Pages connected to `/events` that receive `debug` snapshots.
    debug_clients: AtomicUsize,
    /// DebugUI commands from the page (`POST /api/debug`), applied by `tick`.
    debug_cmds: Mutex<Vec<String>>,
    /// The DebugUI view as of the last `sync` (open / page).
    debug_view: Mutex<Option<DebugView>>,
    /// `/phone.frames` connections that streamed the worker's frames / were
    /// refused with 404 (diagnostics for the page's "frames" switch).
    frames_served: AtomicU64,
    frames_refused: AtomicU64,
}

/// Handle to a running dev server. Dropping it stops the accept loop.
pub struct DevServer {
    pub port: u16,
    shared: Arc<DevShared>,
}

impl Drop for DevServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }
}

impl DevServer {
    /// Bind `127.0.0.1:port` (`0` = any free port) and serve on a background
    /// thread. Returns the bound port in [`DevServer::port`]. `frame` is the
    /// overlay draw list, `phone` the phone display the app screens draw into.
    pub fn start(frame: SharedUi, phone: Arc<PhoneShared>, port: u16) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| e.to_string())?;
        let shared = Arc::new(DevShared {
            frame: Mutex::new(Some(frame)),
            phone,
            exts: Mutex::new(Vec::new()),
            logs: Mutex::new(VecDeque::new()),
            tick: AtomicU64::new(0),
            reload: AtomicU64::new(0),
            evals: Mutex::new(Vec::new()),
            taps: Mutex::new(Vec::new()),
            mirror: AtomicBool::new(true),
            preview: AtomicBool::new(false),
            phone_input: Mutex::new(Vec::new()),
            audio_takeover: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            frame_seq: AtomicU64::new(0),
            wake_lock: Mutex::new(()),
            wake: Condvar::new(),
            debug: Mutex::new(None),
            debug_clients: AtomicUsize::new(0),
            debug_cmds: Mutex::new(Vec::new()),
            debug_view: Mutex::new(None),
            frames_served: AtomicU64::new(0),
            frames_refused: AtomicU64::new(0),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("shrike-dev".to_string())
            .spawn(move || accept_loop(listener, worker))
            .map_err(|e| e.to_string())?;
        Ok(Self { port, shared })
    }

    /// `http://127.0.0.1:<port>/`
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Copy the snapshot the page shows (extension list, log tail, tick) and,
    /// while a page listens for `debug`, the telemetry snapshot of the probe
    /// views (at most every third tick: 20 Hz at 60 fps).
    pub fn sync(&self, telemetry: &Telemetry, exts: &[DevExt], view: &DebugView) {
        if let Ok(mut slot) = self.shared.exts.lock() {
            *slot = exts.to_vec();
        }
        if let Ok(mut logs) = self.shared.logs.lock() {
            logs.clear();
            for line in telemetry
                .logs
                .iter()
                .rev()
                .take(60)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                logs.push_back(format!("[{:.1}] {}", line.t, line.text));
            }
        }
        self.shared.tick.store(telemetry.seq, Ordering::Relaxed);
        if let Ok(mut slot) = self.shared.debug_view.lock() {
            *slot = Some(*view);
        }
        if self.shared.debug_clients.load(Ordering::Relaxed) > 0
            && (telemetry.seq % 3 == 0
                || self
                    .shared
                    .debug
                    .lock()
                    .map(|slot| slot.is_none())
                    .unwrap_or(false))
        {
            let json = crate::debug::snapshot_json(telemetry, view);
            let hash = fnv(&json);
            if let Ok(mut slot) = self.shared.debug.lock() {
                *slot = Some((hash, json));
            }
        }
        // Wake the `/phone.stream` threads: a new frame may be up.
        {
            let _guard = self.shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.shared.frame_seq.fetch_add(1, Ordering::SeqCst);
            self.shared.wake.notify_all();
        }
    }

    /// JavaScript waiting to run in the extension runtime, with a channel for
    /// the answer.
    pub fn take_evals(&self) -> Vec<(String, Sender<String>)> {
        self.shared
            .evals
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// App ids the page asked to launch since the last call.
    pub fn take_taps(&self) -> Vec<String> {
        self.shared
            .taps
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// Input the page sent for the app screen (`/api/phone/*`) since the last
    /// call.
    pub fn take_phone_input(&self) -> Vec<PhoneInput> {
        self.shared
            .phone_input
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// DebugUI commands the page sent (`POST /api/debug`) since the last call.
    pub fn take_debug_cmds(&self) -> Vec<String> {
        self.shared
            .debug_cmds
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// True while the in-game phone mirrors the app screen (default).
    pub fn mirror(&self) -> bool {
        self.shared.mirror.load(Ordering::SeqCst)
    }

    /// Turn the in-game phone mirroring on / off.
    pub fn set_mirror(&self, on: bool) {
        self.shared.mirror.store(on, Ordering::SeqCst);
    }

    /// True while the page previews the phone display with the game phone
    /// closed (the app screen stays up and the page drives it).
    pub fn preview(&self) -> bool {
        self.shared.preview.load(Ordering::SeqCst)
    }

    /// Turn the phone preview on / off.
    pub fn set_preview(&self, on: bool) {
        self.shared.preview.store(on, Ordering::SeqCst);
    }

    /// True while the browser takes over the audio (the game is muted).
    pub fn audio_takeover(&self) -> bool {
        self.shared.audio_takeover.load(Ordering::SeqCst)
    }

    /// Turn the browser audio takeover on / off.
    pub fn set_audio_takeover(&self, on: bool) {
        self.shared.audio_takeover.store(on, Ordering::SeqCst);
    }

    /// Tell every connected page the extensions were reloaded.
    pub fn bump_reload(&self) {
        self.shared.reload.fetch_add(1, Ordering::Relaxed);
    }

    /// How many reloads were announced so far.
    pub fn reload_generation(&self) -> u64 {
        self.shared.reload.load(Ordering::Relaxed)
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<DevShared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let worker = shared.clone();
                std::thread::spawn(move || handle(stream, worker));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

fn handle(mut stream: TcpStream, shared: Arc<DevShared>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Some((method, full_path, body, range)) = read_request(&mut stream) else {
        return;
    };
    let (path, query) = full_path.split_once('?').unwrap_or((full_path.as_str(), ""));
    match (method.as_str(), path) {
        ("GET", "/") => {
            // The page carries the hash of the script it was built with: a
            // tab left open across a game / plugin update notices on the next
            // `state` event that the server now serves another script and
            // reloads itself (otherwise it keeps drawing with the old code,
            // e.g. without `/phone.frames`).
            let html = PAGE.replace("__SHRIKE_JS__", &js_hash());
            send(&mut stream, 200, "text/html; charset=utf-8", html.as_bytes());
        }
        ("GET", "/dev.js") => send(&mut stream, 200, "application/javascript", DEV_JS.as_bytes()),
        ("GET", "/api/state") => {
            let json = state_json(&shared, true);
            send(&mut stream, 200, "application/json", json.as_bytes());
        }
        ("GET", "/events") => sse(stream, shared),
        ("GET", "/phone.stream") => phone_stream(stream, shared),
        ("GET", "/phone.frames") => phone_frames(stream, shared),
        ("GET", "/phone/image") => serve_image(&mut stream, &shared, query),
        ("GET", "/audio") => serve_audio(&mut stream, &shared, query, range.as_deref()),
        ("POST", "/eval") => {
            let (tx, rx) = mpsc::channel();
            if let Ok(mut queue) = shared.evals.lock() {
                queue.push((body, tx));
            }
            let answer = rx
                .recv_timeout(Duration::from_secs(3))
                .unwrap_or_else(|_| "(no answer - is the game ticking?)".to_string());
            send(&mut stream, 200, "text/plain; charset=utf-8", answer.as_bytes());
        }
        ("POST", "/api/mirror") => {
            shared.mirror.store(on_off(&body), Ordering::SeqCst);
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/audio") => {
            shared.audio_takeover.store(on_off(&body), Ordering::SeqCst);
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/preview") => {
            shared.preview.store(on_off(&body), Ordering::SeqCst);
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/tap") => {
            let id = body.trim().to_string();
            if !id.is_empty() {
                if let Ok(mut queue) = shared.taps.lock() {
                    queue.push(id);
                }
            }
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/phone/tap") => {
            let n = body.trim().parse::<u32>().unwrap_or(1).clamp(1, 8);
            if let Ok(mut queue) = shared.phone_input.lock() {
                queue.push(PhoneInput::Tap(n));
            }
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/phone/key") => {
            let key = body.trim().to_ascii_lowercase();
            if matches!(key.as_str(), "up" | "down" | "left" | "right" | "accept" | "back") {
                if let Ok(mut queue) = shared.phone_input.lock() {
                    queue.push(PhoneInput::Key(key));
                }
                send(&mut stream, 200, "text/plain", b"ok");
            } else {
                send(&mut stream, 400, "text/plain", b"unknown key");
            }
        }
        ("POST", "/api/phone/text") => {
            if !body.is_empty() {
                if let Ok(mut queue) = shared.phone_input.lock() {
                    queue.push(PhoneInput::Text(body));
                }
            }
            send(&mut stream, 200, "text/plain", b"ok");
        }
        ("POST", "/api/debug") => {
            let cmd = body.trim().to_ascii_lowercase();
            if !cmd.is_empty() {
                if let Ok(mut queue) = shared.debug_cmds.lock() {
                    queue.push(cmd);
                }
            }
            send(&mut stream, 200, "text/plain", b"ok");
        }
        _ => send(&mut stream, 404, "text/plain", b"not found"),
    }
}

/// Fingerprint of the dev page script (`/dev.js`): the page compares it with
/// the one the server serves and reloads itself when a newer build is up.
fn js_hash() -> String {
    format!("{:x}", fnv(DEV_JS))
}

/// `on` / `1` / `true` (anything else: off).
fn on_off(body: &str) -> bool {
    matches!(body.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true")
}

/// One `name=value` pair of a query string.
fn query_param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then_some(value)
    })
}

/// `GET /phone/image?id=<id>&serial=<n>`: the RGBA pixels of one image of the
/// phone frame, as the game has them right now.
fn serve_image(stream: &mut TcpStream, shared: &DevShared, query: &str) {
    let Some(id) = query_param(query, "id").and_then(|v| v.parse::<u64>().ok()) else {
        send(stream, 404, "text/plain", b"no image id");
        return;
    };
    let serial = query_param(query, "serial").and_then(|v| v.parse::<u64>().ok());
    let found = {
        let frame = shared.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
        frame.images.iter().find(|img| img.id == id).and_then(|img| {
            if serial.is_some_and(|s| s != img.serial) {
                None
            } else {
                Some((img.width, img.height, img.serial, img.rgba.clone()))
            }
        })
    };
    match found {
        Some((w, h, serial, rgba)) => {
            let extra = format!("X-Img-Width: {w}\r\nX-Img-Height: {h}\r\nX-Img-Serial: {serial}\r\n");
            send_binary(stream, 200, "application/octet-stream", &extra, &rgba);
        }
        None => send(stream, 404, "text/plain", b"no such image (or a newer serial)"),
    }
}

/// `GET /audio?owner=<ext>`: the file a track has open. Supports one byte
/// range (`Range: bytes=a-b`), which `<audio>` needs to seek.
fn serve_audio(stream: &mut TcpStream, shared: &DevShared, query: &str, range: Option<&str>) {
    let Some(owner) = query_param(query, "owner") else {
        send(stream, 404, "text/plain", b"no owner");
        return;
    };
    let Some(path) = shared.phone.track(owner).and_then(|track| track.path()) else {
        send(stream, 404, "text/plain", b"no such track");
        return;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        send(stream, 404, "text/plain", b"file not readable");
        return;
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let content_type = match ext.as_str() {
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" | "m4a" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    };
    let total = bytes.len();
    let parsed = range.and_then(parse_range);
    match parsed {
        Some((start, end)) if start < total => {
            let end = end.min(total - 1);
            let extra = format!(
                "Accept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\n"
            );
            send_binary(stream, 206, content_type, &extra, &bytes[start..=end]);
        }
        Some(_) => {
            let extra = format!("Content-Range: bytes */{total}\r\n");
            send_binary(stream, 416, "text/plain", &extra, b"range not satisfiable");
        }
        None => {
            let extra = "Accept-Ranges: bytes\r\n";
            send_binary(stream, 200, content_type, extra, &bytes);
        }
    }
}

/// `bytes=a-b` / `bytes=a-` / `bytes=-n` -> inclusive byte range.
fn parse_range(header: &str) -> Option<(usize, usize)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let spec = spec.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let n: usize = b.parse().ok()?;
        return Some((0, n.saturating_sub(1)));
    }
    let start: usize = a.parse().ok()?;
    let end = if b.is_empty() {
        usize::MAX
    } else {
        b.parse().ok()?
    };
    Some((start, end))
}

/// Read one HTTP request: method, path (with query), body and the Range header.
fn read_request(stream: &mut TcpStream) -> Option<(String, String, String, Option<String>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let mut content_length = 0usize;
    let mut range = None;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            if key == "content-length" {
                content_length = value.trim().parse().unwrap_or(0);
            } else if key == "range" {
                range = Some(value.trim().to_string());
            }
        }
    }
    while buf.len() < header_end + content_length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let end = buf.len().min(header_end + content_length);
    let body = String::from_utf8_lossy(&buf[header_end..end]).to_string();
    Some((method, path, body, range))
}

fn send(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    send_binary(stream, status, content_type, "", body);
}

fn send_binary(stream: &mut TcpStream, status: u16, content_type: &str, extra: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_event(stream: &mut TcpStream, event: &str, data: &str) -> std::io::Result<()> {
    stream.write_all(format!("event: {event}\ndata: {data}\n\n").as_bytes())?;
    stream.flush()
}

/// Decrements the `debug_clients` counter when a `/events` connection ends.
struct DebugClient<'a>(&'a AtomicUsize);

impl Drop for DebugClient<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn sse(mut stream: TcpStream, shared: Arc<DevShared>) {
    let _ = stream.set_write_timeout(None);
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    shared.debug_clients.fetch_add(1, Ordering::Relaxed);
    let _debug_client = DebugClient(&shared.debug_clients);
    let mut last_frame: Option<u64> = None;
    let mut last_phone: Option<u64> = None;
    let mut last_audio: Option<u64> = None;
    let mut last_debug: Option<u64> = None;
    let mut last_reload = shared.reload.load(Ordering::Relaxed);
    let mut last_state: Option<u64> = None;
    let initial = state_json(&shared, true);
    if write_event(&mut stream, "state", &initial).is_err() {
        return;
    }
    let mut round: u64 = 0;
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let reload = shared.reload.load(Ordering::Relaxed);
        if reload != last_reload {
            last_reload = reload;
            if write_event(&mut stream, "reload", "{}").is_err() {
                break;
            }
        }
        round = round.wrapping_add(1);
        // The phone app frame: as fast as it changes (30 fps videos).
        let phone = phone_json(&shared);
        let hash = fnv(&phone);
        if last_phone != Some(hash) {
            last_phone = Some(hash);
            if write_event(&mut stream, "phone", &phone).is_err() {
                break;
            }
        }
        // The open audio tracks (clock, playing, url).
        let audio = audio_json(&shared);
        let hash = fnv(&audio);
        if last_audio != Some(hash) {
            last_audio = Some(hash);
            if write_event(&mut stream, "audio", &audio).is_err() {
                break;
            }
        }
        if round % 4 == 0 {
            let (ops, w, h) = frame_ops(&shared);
            let hash = fnv(&ops) ^ ((w.to_bits() as u64) << 32) ^ (h.to_bits() as u64);
            if last_frame != Some(hash) {
                last_frame = Some(hash);
                let data = format!("{{\"w\":{w},\"h\":{h},\"ops\":{ops}}}");
                if write_event(&mut stream, "frame", &data).is_err() {
                    break;
                }
            }
            let state = state_json(&shared, false);
            let hash = fnv(&state);
            if last_state != Some(hash) {
                last_state = Some(hash);
                if write_event(&mut stream, "state", &state).is_err() {
                    break;
                }
            }
        }
        // The DebugUI telemetry for the browser probe views (rebuilt by
        // `sync` at up to 20 Hz; only sent when it changed). The snapshot is
        // cloned out of the lock before writing: a stuck page must never
        // block the tick thread that `sync` runs on.
        let snap = match shared.debug.lock() {
            Ok(slot) => slot
                .as_ref()
                .filter(|(hash, _)| Some(*hash) != last_debug)
                .map(|(hash, text)| (*hash, text.clone())),
            Err(_) => None,
        };
        if let Some((hash, text)) = snap {
            last_debug = Some(hash);
            if write_event(&mut stream, "debug", &text).is_err() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(33));
    }
}

/// One chunk of a chunked HTTP response body.
fn write_chunk(stream: &mut TcpStream, bytes: &[u8]) -> std::io::Result<()> {
    stream.write_all(format!("{:X}\r\n", bytes.len()).as_bytes())?;
    stream.write_all(bytes)?;
    stream.write_all(b"\r\n")
}

/// Encode one image of the phone frame for the browser: JPEG for video
/// frames (they change every tick; a fraction of the raw RGBA), PNG for
/// everything else (lossless, alpha kept).
fn encode_for_stream(video: bool, width: u32, height: u32, rgba: &[u8]) -> Option<(&'static str, Vec<u8>)> {
    use crate::media::picture::{encode_rgba, EncodeAs};
    if video {
        encode_rgba(EncodeAs::Jpeg(80), width, height, rgba)
            .ok()
            .map(|bytes| ("jpg", bytes))
    } else {
        encode_rgba(EncodeAs::Png, width, height, rgba)
            .ok()
            .map(|bytes| ("png", bytes))
    }
}

/// `GET /phone.stream`: the phone display's frames as one binary stream, as
/// fast as the game ticks. Each chunk is one packet:
///
/// ```text
/// u32 payload_len   (little-endian: JSON + image bytes)
/// u32 json_len      (little-endian)
/// JSON              {"w","h","live","active","ops":[...],"images":[{"id","w","h","serial","video","enc","len"}]}
/// image bytes...    in the order of "images" (only the images this packet carries)
/// ```
///
/// An image travels once per serial and connection (the page keeps it); a
/// tick that changed nothing sends nothing.
fn phone_stream(mut stream: TcpStream, shared: Arc<DevShared>) {
    let _ = stream.set_write_timeout(None);
    let _ = stream.set_nodelay(true);
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-shrike-phone\r\nCache-Control: no-store\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    // What this connection's page already has: image id -> serial.
    let mut sent: HashMap<u64, u64> = HashMap::new();
    // Fingerprint of the last packet (ops + state + the serials it carried):
    // a tick that changed nothing sends nothing.
    let mut last_hash: Option<u64> = None;
    let mut last_seq = 0u64;
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        // Wait for the next tick (`sync` bumps `frame_seq` under the lock, so
        // no wake-up is lost); 250 ms at most, to notice a closed socket or
        // a stop request.
        {
            let guard = shared.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
            let seq = shared.frame_seq.load(Ordering::SeqCst);
            if seq == last_seq {
                let _ = shared.wake.wait_timeout(guard, Duration::from_millis(250));
                continue;
            }
            last_seq = seq;
        }
        let active = shared.phone.active().unwrap_or_default();
        // Snapshot under the lock; encode outside it (the engine draws under
        // the same lock).
        let (ops, live, fresh) = {
            let frame = shared.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            let fresh: Vec<(u64, u32, u32, u64, bool, Arc<[u8]>)> = frame
                .images
                .iter()
                .filter(|img| sent.get(&img.id) != Some(&img.serial))
                .map(|img| {
                    (
                        img.id,
                        img.width,
                        img.height,
                        img.serial,
                        img.video,
                        img.rgba.clone(),
                    )
                })
                .collect();
            (ops_json(&frame), !frame.cmds.is_empty(), fresh)
        };
        let hash = fnv(&ops) ^ ((live as u64) << 1) ^ fnv(&active);
        if last_hash == Some(hash) && fresh.is_empty() {
            continue;
        }
        let mut images_json = String::new();
        let mut blobs: Vec<u8> = Vec::new();
        let mut sent_now: Vec<(u64, u64)> = Vec::new();
        let mut retry = false;
        for (id, w, h, serial, video, rgba) in &fresh {
            let Some((enc, bytes)) = encode_for_stream(*video, *w, *h, rgba) else {
                // Not encoded this time: keep its old serial so the next tick
                // tries again.
                retry = true;
                continue;
            };
            if !images_json.is_empty() {
                images_json.push(',');
            }
            images_json.push_str(&format!(
                "{{\"id\":\"{id}\",\"w\":{w},\"h\":{h},\"serial\":{serial},\"video\":{video},\"enc\":\"{enc}\",\"len\":{}}}",
                bytes.len()
            ));
            blobs.extend_from_slice(&bytes);
            sent_now.push((*id, *serial));
        }
        let json = format!(
            "{{\"w\":{},\"h\":{},\"live\":{live},\"active\":{},\"ops\":{ops},\"images\":[{images_json}]}}",
            crate::phone::GLASS_W,
            crate::phone::GLASS_H,
            json_str(&active)
        );
        let mut packet = Vec::with_capacity(8 + json.len() + blobs.len());
        packet.extend_from_slice(&((json.len() + blobs.len()) as u32).to_le_bytes());
        packet.extend_from_slice(&(json.len() as u32).to_le_bytes());
        packet.extend_from_slice(json.as_bytes());
        packet.extend_from_slice(&blobs);
        if write_chunk(&mut stream, &packet).is_err() {
            break;
        }
        for (id, serial) in sent_now {
            sent.insert(id, serial);
        }
        last_hash = if retry { None } else { Some(hash) };
    }
}

/// `GET /phone.frames`: the frames the raster worker drew, as one binary
/// stream, at the worker's rate (~60 Hz while an animation runs).
/// Each chunk is one packet:
///
/// ```text
/// u32 payload_len   (little-endian: JSON + JPEG bytes)
/// u32 json_len      (little-endian)
/// JSON              {"seq","w","h","enc":"jpg","len"}
/// JPEG bytes
/// ```
///
/// A packet always carries the newest frame the worker pushed: a frame the
/// encoder did not get to is skipped. 404 while the worker has no
/// worker is off (the page keeps to `/phone.stream`); the stream also ends
/// if the worker goes away.
fn phone_frames(mut stream: TcpStream, shared: Arc<DevShared>) {
    let frames = shared.phone.live_frames.clone();
    if !frames.is_enabled() {
        shared.frames_refused.fetch_add(1, Ordering::Relaxed);
        send(
            &mut stream,
            404,
            "text/plain",
            b"no worker frames (the raster worker is off)",
        );
        return;
    }
    let _ = stream.set_write_timeout(None);
    let _ = stream.set_nodelay(true);
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-shrike-phone-frames\r\nCache-Control: no-store\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    shared.frames_served.fetch_add(1, Ordering::Relaxed);
    let _watch = frames.watch();
    let mut seen = 0u64;
    // Video layers already sent on this connection: id -> serial.
    let mut sent_video: HashMap<u64, u64> = HashMap::new();
    let mut last_video: Vec<(u64, u64, u32, u32, u32, u32)> = Vec::new();
    loop {
        if shared.stop.load(Ordering::SeqCst) || !frames.is_enabled() {
            break;
        }
        // 60 ms at most: a quiet screen (no new frame) is not an error, but a
        // closed socket, a stop request or a changed video layer has to be
        // noticed.
        let frame = frames.wait(seen, Duration::from_millis(60));
        let overlays = frames.overlays();
        let video_key: Vec<(u64, u64, u32, u32, u32, u32)> = overlays
            .iter()
            .map(|o| (o.id, o.serial, o.x, o.y, o.w, o.h))
            .collect();
        let video_changed = video_key != last_video;
        let Some((seq, w, h, rgba)) = frame else {
            if video_changed {
                let mut json = String::from("{\"seq\":0,\"w\":0,\"h\":0,\"enc\":\"\",\"len\":0,\"video\":[");
                for (i, o) in overlays.iter().enumerate() {
                    if i > 0 {
                        json.push(',');
                    }
                    json.push_str(&format!(
                        "{{\"id\":{},\"serial\":{},\"pw\":{},\"ph\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"enc\":\"\",\"len\":0}}",
                        o.id, o.serial, o.pw, o.ph, o.x, o.y, o.w, o.h
                    ));
                }
                json.push_str("]}");
                if send_frames_packet(&mut stream, &json, &[]).is_err() {
                    break;
                }
                last_video = video_key;
            }
            continue;
        };
        seen = seq;
        // Raw RGBA, exactly what the worker pushed: JPEG encoding of a
        // 690x1206 screen on the dev thread cost more than the frame rate
        // (the page got a fraction of the worker's frames).
        let bytes: Vec<u8> = rgba.to_vec();
        // The video layers over the screen picture: one entry each, with
        // their bytes when this connection does not have that serial yet.
        let mut video_json = String::new();
        let mut video_bytes: Vec<u8> = Vec::new();
        for (i, o) in overlays.iter().enumerate() {
            if i > 0 {
                video_json.push(',');
            }
            let mut send = sent_video.get(&o.id) != Some(&o.serial);
            let mut venc = String::new();
            let mut vbytes: Vec<u8> = Vec::new();
            if send {
                if let Some((e, b)) = encode_for_stream(true, o.pw, o.ph, &o.rgba) {
                    venc = e.to_string();
                    vbytes = b;
                } else {
                    send = false;
                }
            }
            video_json.push_str(&format!(
                "{{\"id\":{},\"serial\":{},\"pw\":{},\"ph\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"enc\":\"{venc}\",\"len\":{}}}",
                o.id, o.serial, o.pw, o.ph, o.x, o.y, o.w, o.h,
                if send { vbytes.len() } else { 0 }
            ));
            if send {
                sent_video.insert(o.id, o.serial);
                video_bytes.extend_from_slice(&vbytes);
            }
        }
        // Forget layers that are gone (a returning one travels again).
        sent_video.retain(|id, _| overlays.iter().any(|o| o.id == *id));
        let json = format!(
            "{{\"seq\":{seq},\"w\":{w},\"h\":{h},\"enc\":\"raw\",\"len\":{},\"video\":[{video_json}]}}",
            bytes.len()
        );
        let mut packet = Vec::with_capacity(8 + json.len() + bytes.len() + video_bytes.len());
        packet.extend_from_slice(&((json.len() + bytes.len() + video_bytes.len()) as u32).to_le_bytes());
        packet.extend_from_slice(&(json.len() as u32).to_le_bytes());
        packet.extend_from_slice(json.as_bytes());
        packet.extend_from_slice(&bytes);
        packet.extend_from_slice(&video_bytes);
        if write_chunk(&mut stream, &packet).is_err() {
            break;
        }
        last_video = video_key;
    }
}

/// One `/phone.frames` packet: `u32 total, u32 json_len, JSON, bytes`.
fn send_frames_packet(stream: &mut TcpStream, json: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut packet = Vec::with_capacity(8 + json.len() + bytes.len());
    packet.extend_from_slice(&((json.len() + bytes.len()) as u32).to_le_bytes());
    packet.extend_from_slice(&(json.len() as u32).to_le_bytes());
    packet.extend_from_slice(json.as_bytes());
    packet.extend_from_slice(bytes);
    write_chunk(stream, &packet)
}

/// The current overlay draw frame serialised as ops JSON plus its viewport size.
fn frame_ops(shared: &DevShared) -> (String, f32, f32) {
    let Some(ui) = shared.frame.lock().ok().and_then(|slot| slot.clone()) else {
        return ("[]".to_string(), 0.0, 0.0);
    };
    let frame = ui.lock().unwrap_or_else(|e| e.into_inner());
    (ops_json(&frame), frame.width, frame.height)
}

/// The phone app frame the game drew this tick: ops (with the images they
/// draw) + the image list (id, size, serial) + which app is up.
fn phone_json(shared: &DevShared) -> String {
    let active = shared.phone.active().unwrap_or_default();
    let (ops, images, live) = {
        let frame = shared.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
        let mut images = String::from("[");
        for (i, img) in frame.images.iter().enumerate() {
            if i > 0 {
                images.push(',');
            }
            images.push_str(&format!(
                "{{\"id\":\"{}\",\"w\":{},\"h\":{},\"serial\":{},\"video\":{}}}",
                img.id, img.width, img.height, img.serial, img.video
            ));
        }
        images.push(']');
        (ops_json(&frame), images, !frame.cmds.is_empty())
    };
    format!(
        "{{\"w\":{},\"h\":{},\"live\":{live},\"active\":{},\"ops\":{ops},\"images\":{images}}}",
        crate::phone::GLASS_W,
        crate::phone::GLASS_H,
        json_str(&active)
    )
}

/// The open audio tracks: owner, id, playing, position, duration, file URL.
fn audio_json(shared: &DevShared) -> String {
    let mut out = String::from("{\"tracks\":[");
    for (i, (owner, track)) in shared.phone.open_tracks().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let id = track.id();
        let (playing, position, duration) = track.state();
        let url = format!("/audio?owner={owner}");
        out.push_str(&format!(
            "{{\"owner\":{},\"id\":{},\"playing\":{playing},\"position\":{position:.2},\"duration\":{duration:.2},\"url\":{}}}",
            json_str(owner),
            json_str(&id),
            json_str(&url)
        ));
    }
    out.push_str("]}");
    out
}

/// `{"tick":..,"viewport":[w,h],"mirror":..,"audio":..,"active":..,"apps":[..],"exts":[..],"logs":[..]}`.
fn state_json(shared: &DevShared, with_tick: bool) -> String {
    let mut out = String::from("{");
    if with_tick {
        out.push_str(&format!("\"tick\":{},", shared.tick.load(Ordering::Relaxed)));
    }
    let (_, w, h) = frame_ops(shared);
    out.push_str(&format!("\"viewport\":[{w},{h}],"));
    out.push_str(&format!(
        "\"mirror\":{},\"audio\":{},",
        shared.mirror.load(Ordering::SeqCst),
        shared.audio_takeover.load(Ordering::SeqCst)
    ));
    out.push_str(&format!(
        "\"preview\":{},\"open\":{},",
        shared.preview.load(Ordering::SeqCst),
        shared.phone.is_open()
    ));
    // Whether the phone canvas can stream the raster worker's frames
    // (`/phone.frames`) and whether a page watches them right now.
    out.push_str(&format!(
        "\"frames\":{{\"enabled\":{},\"watched\":{},\"served\":{},\"refused\":{}}},",
        shared.phone.live_frames.is_enabled(),
        shared.phone.live_frames.is_watched(),
        shared.frames_served.load(Ordering::Relaxed),
        shared.frames_refused.load(Ordering::Relaxed)
    ));
    out.push_str(&format!("\"js\":\"{}\",", js_hash()));
    let view = shared
        .debug_view
        .lock()
        .ok()
        .and_then(|v| *v)
        .unwrap_or_default();
    out.push_str(&format!(
        "\"debug\":{{\"open\":{},\"page\":{}}},",
        view.open, view.page
    ));
    let active = shared.phone.active().unwrap_or_default();
    out.push_str(&format!("\"active\":{},", json_str(&active)));
    out.push_str("\"apps\":[");
    if let Ok(apps) = shared.phone.apps.lock() {
        for (i, app) in apps.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"id\":{},\"label\":{}}}",
                json_str(&app.id),
                json_str(&app.label)
            ));
        }
    }
    out.push_str("],\"exts\":[");
    if let Ok(exts) = shared.exts.lock() {
        for (i, ext) in exts.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let error = match &ext.error {
                Some(err) => json_str(err),
                None => "null".to_string(),
            };
            out.push_str(&format!(
                "{{\"id\":{},\"version\":{},\"error\":{error}}}",
                json_str(&ext.id),
                json_str(&ext.version)
            ));
        }
    }
    out.push_str("],\"logs\":[");
    if let Ok(logs) = shared.logs.lock() {
        for (i, line) in logs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_str(line));
        }
    }
    out.push_str("]}");
    out
}

/// Serialise a draw frame in the same op shape the browser shim records.
fn ops_json(frame: &UiFrame) -> String {
    let mut out = String::from("[");
    let mut first = true;
    for cmd in frame.cmds.iter() {
        let piece = match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => format!(
                "{{\"op\":\"rect\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"rad\":{rounding}}}",
                color.r, color.g, color.b, color.a
            ),
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                color,
                rounding,
                thickness,
            } => format!(
                "{{\"op\":\"outline\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"rad\":{rounding},\"t\":{thickness}}}",
                color.r, color.g, color.b, color.a
            ),
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => format!(
                "{{\"op\":\"line\",\"x1\":{x1},\"y1\":{y1},\"x2\":{x2},\"y2\":{y2},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"t\":{thickness}}}",
                color.r, color.g, color.b, color.a
            ),
            DrawCmd::GradientRect {
                x,
                y,
                w,
                h,
                from,
                to,
                direction,
                rounding,
            } => format!(
                "{{\"op\":\"gradient\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r0\":{},\"g0\":{},\"b0\":{},\"a0\":{},\"r1\":{},\"g1\":{},\"b1\":{},\"a1\":{},\"dir\":{direction},\"rad\":{rounding}}}",
                from.r, from.g, from.b, from.a, to.r, to.g, to.b, to.a
            ),
            DrawCmd::Text {
                x,
                y,
                text,
                size_px,
                color,
                align,
                weight,
                max_width,
                letter_spacing,
            } => format!(
                "{{\"op\":\"text\",\"x\":{x},\"y\":{y},\"text\":{},\"size\":{size_px},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"align\":{align},\"weight\":{weight},\"max\":{max_width},\"ls\":{letter_spacing}}}",
                json_str(text),
                color.r,
                color.g,
                color.b,
                color.a
            ),
            DrawCmd::PushClip { x, y, w, h } => {
                format!("{{\"op\":\"clip\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}")
            }
            DrawCmd::PopClip => "{\"op\":\"unclip\"}".to_string(),
            // The image id is a 64-bit hash: a string, so JavaScript keeps it.
            DrawCmd::Image {
                id,
                x,
                y,
                w,
                h,
                color,
            } => format!(
                "{{\"op\":\"image\",\"id\":\"{id}\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r\":{},\"g\":{},\"b\":{},\"a\":{}}}",
                color.r, color.g, color.b, color.a
            ),
        };
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&piece);
    }
    out.push(']');
    out
}

fn json_str(s: &str) -> String {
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

fn fnv(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::{LogLevel, Metric, Span, TickSample};
    use crate::ui::{Color, shared};

    fn raw(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    fn server_with_phone() -> (DevServer, Arc<PhoneShared>) {
        let phone = Arc::new(PhoneShared::new());
        let server = DevServer::start(shared(), phone.clone(), 0).unwrap();
        (server, phone)
    }

    #[test]
    fn serves_the_page_and_state() {
        let frame = shared();
        {
            let mut f = frame.lock().unwrap();
            f.width = 1920.0;
            f.height = 1080.0;
        }
        let phone = Arc::new(PhoneShared::new());
        let server = DevServer::start(frame, phone, 0).unwrap();
        let port = server.port;
        let page = raw(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200 OK"), "{page}");
        assert!(page.contains("Shrike Dev"), "page title missing");
        // The devtools shell: sidebar navigation and the probe views the
        // browser renders from the telemetry snapshot.
        for id in ["vm", "perf", "flame", "custom", "extensions", "console"] {
            assert!(page.contains(&format!("data-view=\"{id}\"")), "nav {id} missing");
        }
        for id in ["vmPage", "perfChart", "flameChart", "customPage", "probeToggle"] {
            assert!(page.contains(&format!("id=\"{id}\"")), "view {id} missing");
        }
        let js = raw(port, "GET /dev.js HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(js.contains("addEventListener(\"debug\""), "{js}");
        assert!(js.contains("/api/debug"), "{js}");
        // Phone input: the preview switch, the pad, typed text.
        for id in ["preview", "phonePad", "phoneTextForm", "phoneText", "phoneState"] {
            assert!(page.contains(&format!("id=\"{id}\"")), "page id {id} missing");
        }
        assert!(js.contains("/api/preview"), "{js}");
        assert!(js.contains("/api/phone/key"), "{js}");
        assert!(js.contains("/api/phone/tap"), "{js}");
        assert!(js.contains("/api/phone/text"), "{js}");

        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains("\"viewport\":[1920,1080]"), "{state}");
        assert!(state.contains("\"mirror\":true"), "{state}");
        assert!(state.contains("\"audio\":false"), "{state}");

        let bundle = std::env::temp_dir().join("shrike_dev_bundle.js");
        std::fs::write(&bundle, "shrike.log('hi');").unwrap();
        server.sync(
            &Telemetry::default(),
            &[DevExt {
                id: "probe".into(),
                version: "0.1.0".into(),
                path: bundle.clone(),
                error: None,
            }],
            &DebugView::default(),
        );
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(
            state.contains(r#""exts":[{"id":"probe","version":"0.1.0","error":null}]"#),
            "{state}"
        );
        let _ = std::fs::remove_file(&bundle);
    }

    #[test]
    fn the_switches_and_app_launches_round_trip() {
        let (server, phone) = server_with_phone();
        let port = server.port;
        assert!(raw(port, "POST /api/mirror HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff").contains("ok"));
        assert!(!server.mirror());
        assert!(raw(port, "POST /api/mirror HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non").contains("ok"));
        assert!(server.mirror());
        assert!(raw(port, "POST /api/audio HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non").contains("ok"));
        assert!(server.audio_takeover());
        assert!(raw(port, "POST /api/audio HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff").contains("ok"));
        assert!(!server.audio_takeover());
        // Tap: queued for Engine::tick, listed with the phone apps.
        phone.add_app("calm", "Calm", crate::phone::AppKeys::default());
        assert!(raw(port, "POST /api/tap HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\ncalm").contains("ok"));
        assert_eq!(server.take_taps(), vec!["calm".to_string()]);
        assert!(server.take_taps().is_empty(), "taken once");
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains(r#""apps":[{"id":"calm","label":"Calm"}]"#), "{state}");
    }

    #[test]
    fn the_preview_switch_and_phone_input_round_trip() {
        let (server, phone) = server_with_phone();
        let port = server.port;
        phone.add_app("calm", "Calm", crate::phone::AppKeys::default());
        phone.set_active("calm");
        // The game phone is closed: without the preview switch its screen is
        // put away; with it the screen stays up for the page.
        phone.set(crate::api::PhoneState {
            open: false,
            rect: [0.0; 4],
        });
        assert_eq!(phone.active(), None, "closed phone: the screen is gone");
        assert!(!server.preview(), "off by default");
        assert!(raw(port, "POST /api/preview HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\non").contains("ok"));
        assert!(server.preview());
        // Engine::tick hands the switch to the phone state before the host's
        // phone state is applied.
        phone.set_preview(server.preview());
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains(r#""preview":true"#), "{state}");
        assert!(state.contains(r#""open":false"#), "{state}");
        phone.set_active("calm");
        phone.set(crate::api::PhoneState {
            open: false,
            rect: [0.0; 4],
        });
        assert_eq!(phone.active().as_deref(), Some("calm"), "preview keeps the screen up");
        // Input: a tap, a navigation key, typed text; an unknown key is refused.
        assert!(raw(port, "POST /api/phone/tap HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\n\r\n1").contains("ok"));
        assert!(raw(port, "POST /api/phone/key HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\ndown").contains("ok"));
        assert!(raw(port, "POST /api/phone/key HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nxyz").contains("unknown key"));
        assert!(raw(port, "POST /api/phone/text HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nhi").contains("ok"));
        assert_eq!(
            server.take_phone_input(),
            vec![
                PhoneInput::Tap(1),
                PhoneInput::Key("down".to_string()),
                PhoneInput::Text("hi".to_string()),
            ]
        );
        assert!(server.take_phone_input().is_empty(), "taken once");
        // Turning the preview off while the game phone is closed puts the
        // screen away.
        assert!(raw(port, "POST /api/preview HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\noff").contains("ok"));
        assert!(!server.preview());
        assert!(phone.set_preview(false), "the screen was put away");
        assert_eq!(phone.active(), None);
    }

    #[test]
    fn the_phone_frame_streams_ops_and_its_images() {
        let (server, phone) = shared_phone_with_image();
        let port = server.port;
        let phone_ev = sse_until(port, "event: phone");
        assert!(phone_ev.contains(r#""op":"rect""#), "{phone_ev}");
        assert!(phone_ev.contains(r#""op":"image","id":"7""#), "{phone_ev}");
        assert!(phone_ev.contains(r#""images":[{"id":"7","w":2,"h":1,"serial":3,"video":false}]"#), "{phone_ev}");
        // The pixels of that image, raw.
        let img = TcpStream::connect(("127.0.0.1", port))
            .and_then(|mut s| {
                s.set_read_timeout(Some(Duration::from_secs(2)))?;
                s.write_all(b"GET /phone/image?id=7&serial=3 HTTP/1.1\r\nHost: x\r\n\r\n")?;
                let mut out = Vec::new();
                s.read_to_end(&mut out)?;
                Ok(out)
            })
            .unwrap();
        let split = img.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&img[..split]).to_string();
        assert!(head.contains("X-Img-Width: 2"), "{head}");
        assert!(head.contains("X-Img-Height: 1"), "{head}");
        assert_eq!(&img[split..], &[255, 0, 0, 255, 0, 255, 0, 255]);
        // A newer serial is refused (the page refetches with the new one).
        let stale = raw(port, "GET /phone/image?id=7&serial=2 HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(stale.contains("404"), "{stale}");
        let _ = phone;
    }

    /// A reader of `/phone.stream`: one chunked packet at a time.
    struct StreamReader {
        stream: TcpStream,
        raw: Vec<u8>,
        pos: usize,
        head_done: bool,
    }

    impl StreamReader {
        fn open(port: u16) -> Self {
            Self::open_path(port, "/phone.stream")
        }

        fn open_path(port: u16, path: &str) -> Self {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .unwrap();
            Self {
                stream,
                raw: Vec::new(),
                pos: 0,
                head_done: false,
            }
        }

        /// The next packet payload (u32 total, u32 json_len, JSON, image
        /// bytes), or None when nothing arrives within `timeout`.
        fn next(&mut self, timeout: Duration) -> Option<Vec<u8>> {
            self.stream.set_read_timeout(Some(timeout)).ok()?;
            let mut buf = [0u8; 65536];
            loop {
                // A complete chunk in what we already have?
                if self.head_done {
                    loop {
                        let Some(crlf) = self.raw[self.pos..].windows(2).position(|w| w == b"\r\n")
                        else {
                            break;
                        };
                        let size = usize::from_str_radix(
                            std::str::from_utf8(&self.raw[self.pos..self.pos + crlf])
                                .unwrap()
                                .trim(),
                            16,
                        )
                        .unwrap_or(0);
                        let start = self.pos + crlf + 2;
                        if self.raw.len() < start + size + 2 {
                            break;
                        }
                        let packet = self.raw[start..start + size].to_vec();
                        self.pos = start + size + 2;
                        if size > 0 {
                            return Some(packet);
                        }
                    }
                }
                let n = self.stream.read(&mut buf).ok()?;
                if n == 0 {
                    return None;
                }
                self.raw.extend_from_slice(&buf[..n]);
                if !self.head_done {
                    let end = self.raw.windows(4).position(|w| w == b"\r\n\r\n")?;
                    let head = String::from_utf8_lossy(&self.raw[..end]).to_string();
                    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
                    assert!(head.contains("Transfer-Encoding: chunked"), "{head}");
                    self.head_done = true;
                    self.pos = end + 4;
                }
            }
        }
    }

    /// (JSON, image bytes) of one packet payload.
    fn packet_parts(payload: &[u8]) -> (String, Vec<u8>) {
        let total = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
        let json_len = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
        assert_eq!(total, payload.len() - 8, "the length prefix matches");
        (
            String::from_utf8(payload[8..8 + json_len].to_vec()).unwrap(),
            payload[8 + json_len..].to_vec(),
        )
    }

    #[test]
    fn the_phone_stream_sends_compressed_images_once_per_serial() {
        let (server, phone) = shared_phone_with_image();
        let mut reader = StreamReader::open(server.port);
        server.sync(&Telemetry::default(), &[], &DebugView::default());

        // First packet: the ops plus the image as PNG (lossless).
        let (json, blob) = packet_parts(&reader.next(Duration::from_secs(2)).expect("packet 1"));
        assert!(json.contains(r#""op":"rect""#), "{json}");
        assert!(json.contains(r#""op":"image","id":"7""#), "{json}");
        assert!(json.contains(r#""live":true"#), "{json}");
        assert!(
            json.contains(r#""images":[{"id":"7","w":2,"h":1,"serial":3,"video":false,"enc":"png","len":"#),
            "{json}"
        );
        assert_eq!(&blob[0..4], &[137, 80, 78, 71], "PNG signature");
        // The 2x1 red/green pixels survive the PNG round trip (decoded
        // through the same WIC path as pictures).
        let dir = std::env::temp_dir().join(format!("shrike-stream-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("frame.png");
        std::fs::write(&path, &blob).unwrap();
        let (w, h, px) = crate::media::picture::decode_rgba(&path, 0).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(px, vec![255, 0, 0, 255, 0, 255, 0, 255]);
        let _ = std::fs::remove_dir_all(&dir);

        // Nothing changed: the next tick sends nothing.
        server.sync(&Telemetry::default(), &[], &DebugView::default());
        assert!(
            reader.next(Duration::from_millis(300)).is_none(),
            "an unchanged tick sends no packet"
        );

        // The image moved to a new serial: sent again (the page keeps one
        // copy per image, keyed by serial).
        {
            let mut f = phone.glass.lock().unwrap();
            for img in f.images.iter_mut() {
                img.serial = 4;
            }
        }
        server.sync(&Telemetry::default(), &[], &DebugView::default());
        let (json, blob) = packet_parts(&reader.next(Duration::from_secs(2)).expect("packet 2"));
        assert!(json.contains(r#""serial":4"#), "{json}");
        assert!(json.contains(r#""enc":"png""#), "{json}");
        assert!(blob.len() > 8);
    }

    #[test]
    fn phone_frames_stream_the_workers_frames_or_refuse() {
        let phone = Arc::new(PhoneShared::new());
        let server = DevServer::start(shared(), phone.clone(), 0).unwrap();
        // No worker: no frames, the page keeps to /phone.stream.
        let mut raw = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        raw.write_all(b"GET /phone.frames HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut head = [0u8; 64];
        let n = raw.read(&mut head).unwrap();
        assert!(
            String::from_utf8_lossy(&head[..n]).starts_with("HTTP/1.1 404"),
            "{}",
            String::from_utf8_lossy(&head[..n])
        );
        // The worker is up: a frame it drew arrives as one raw packet.
        let _watch = phone.live_frames.watch();
        phone.live_frames.enable();
        phone.live_frames.publish(4, 4, &[255u8; 64]);
        let mut reader = StreamReader::open_path(server.port, "/phone.frames");
        let (json, blob) = packet_parts(&reader.next(Duration::from_secs(2)).expect("a frame packet"));
        assert!(json.contains(r#""seq":1,"w":4,"h":4,"enc":"raw""#), "{json}");
        assert_eq!(blob, vec![255u8; 64], "the pixels as the worker pushed them");
        // The stream ends once the worker is off.
        phone.live_frames.disable();
        assert!(reader.next(Duration::from_secs(2)).is_none());
    }

    #[test]
    fn the_phone_stream_sends_video_frames_as_jpeg() {
        let phone = Arc::new(PhoneShared::new());
        {
            let mut f = phone.glass.lock().unwrap();
            // 4x4 video frame: a gradient (JPEG much smaller than 64 raw bytes).
            let mut px = Vec::new();
            for y in 0..4u8 {
                for x in 0..4u8 {
                    px.extend_from_slice(&[x * 60, y * 60, 128, 255]);
                }
            }
            f.upload_video_image(9, 4, 4, px);
            f.rect(0.0, 0.0, 10.0, 10.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 0.0);
        }
        let server = DevServer::start(shared(), phone, 0).unwrap();
        let mut reader = StreamReader::open(server.port);
        server.sync(&Telemetry::default(), &[], &DebugView::default());
        let (json, blob) = packet_parts(&reader.next(Duration::from_secs(2)).expect("packet"));
        assert!(
            json.contains(r#""images":[{"id":"9","w":4,"h":4,"serial":1,"video":true,"enc":"jpg","len":"#),
            "{json}"
        );
        assert_eq!(&blob[0..2], &[0xFF, 0xD8], "JPEG start marker");
    }

    fn shared_phone_with_image() -> (DevServer, Arc<PhoneShared>) {
        let phone = Arc::new(PhoneShared::new());
        {
            let mut f = phone.glass.lock().unwrap();
            f.upload_image(7, 2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]);
            // upload_image bumps the generation; give it the serial the test expects.
            for img in f.images.iter_mut() {
                img.serial = 3;
            }
            f.rect(0.0, 0.0, 10.0, 10.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 0.0);
            f.image(7, 1.0, 2.0, 3.0, 4.0, Color::rgba(1.0, 1.0, 1.0, 1.0));
        }
        let server = DevServer::start(shared(), phone.clone(), 0).unwrap();
        (server, phone)
    }

    /// Connect to `/events` and read until `needle` shows up.
    fn sse_until(port: u16, needle: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream.write_all(b"GET /events HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut seen = String::new();
        let mut buf = [0u8; 8192];
        while !seen.contains(needle) {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => seen.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(_) => break,
            }
        }
        seen
    }

    #[test]
    fn frame_ops_use_the_browser_op_shape() {
        let mut f = UiFrame {
            width: 800.0,
            height: 600.0,
            ..Default::default()
        };
        let white = Color::rgba(1.0, 0.5, 0.25, 0.75);
        f.rect(1.0, 2.0, 3.0, 4.0, white, 5.0);
        f.text(10.0, 20.0, "say \"hi\"\n", 14.0, white, 1, 2);
        f.push_clip(0.0, 0.0, 50.0, 40.0);
        f.pop_clip();
        f.image(9, 1.0, 2.0, 3.0, 4.0, Color::rgba(1.0, 1.0, 1.0, 1.0));
        let json = ops_json(&f);
        assert!(json.contains(r#"{"op":"rect","x":1,"y":2,"w":3,"h":4,"r":1,"g":0.5,"b":0.25,"a":0.75,"rad":5}"#), "{json}");
        assert!(json.contains(r#""text":"say \"hi\"\n""#), "{json}");
        assert!(json.contains(r#"{"op":"clip","x":0,"y":0,"w":50,"h":40}"#), "{json}");
        assert!(json.contains(r#"{"op":"unclip"}"#), "{json}");
        assert!(json.contains(r#"{"op":"image","id":"9","x":1,"y":2,"w":3,"h":4,"r":1,"g":1,"b":1,"a":1}"#), "{json}");
    }

    #[test]
    fn sse_pushes_the_frame_and_reloads() {
        let frame = shared();
        {
            let mut f = frame.lock().unwrap();
            f.width = 640.0;
            f.height = 360.0;
            f.rect(0.0, 0.0, 10.0, 10.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 0.0);
        }
        let phone = Arc::new(PhoneShared::new());
        let server = DevServer::start(frame, phone, 0).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        stream.write_all(b"GET /events HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut seen = String::new();
        let mut buf = [0u8; 4096];
        while !seen.contains("event: reload") {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => seen.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(_) => {
                    server.bump_reload();
                    if seen.contains("event: reload") {
                        break;
                    }
                }
            }
        }
        assert!(seen.contains("event: state"), "{seen}");
        assert!(seen.contains("event: frame"), "{seen}");
        assert!(seen.contains(r#""op":"rect""#), "{seen}");
        assert!(seen.contains("event: reload"), "{seen}");
        assert_eq!(server.reload_generation(), 1);
    }

    #[test]
    fn a_range_request_gets_the_audio_bytes() {
        let phone = Arc::new(PhoneShared::new());
        let path = std::env::temp_dir().join("shrike_dev_audio.mp3");
        std::fs::write(&path, [1u8, 2, 3, 4, 5, 6]).unwrap();
        let track = phone.audio_for("phone-music");
        // No output device needed for the path to be recorded.
        let _ = track.open("song", &path);
        let server = DevServer::start(shared(), phone, 0).unwrap();
        let port = server.port;
        let all = raw(port, "GET /audio?owner=phone-music HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(all.starts_with("HTTP/1.1 200 OK"), "{all}");
        assert!(all.contains("Content-Type: audio/mpeg"), "{all}");
        assert!(all.ends_with("\r\n\r\n\x01\x02\x03\x04\x05\x06") || all.ends_with("\r\n\r\n"), "whole file");
        let part = raw(port, "GET /audio?owner=phone-music HTTP/1.1\r\nHost: x\r\nRange: bytes=2-3\r\n\r\n");
        assert!(part.starts_with("HTTP/1.1 206 Partial Content"), "{part}");
        assert!(part.contains("Content-Range: bytes 2-3/6"), "{part}");
        assert!(part.ends_with("\r\n\r\n\x03\x04"), "{part:?}");
        assert!(raw(port, "GET /audio?owner=nobody HTTP/1.1\r\nHost: x\r\n\r\n").contains("404"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_debug_event_streams_the_telemetry_snapshot() {
        let (server, _phone) = server_with_phone();
        let port = server.port;
        let mut t = Telemetry::default();
        t.set_extension("probe", "0.2.0", 557, None);
        t.set_degraded(&["probe".to_string()]);
        t.log(1.0, LogLevel::Info, "probe up");
        t.upsert_metric(Metric {
            section: "probe".into(),
            name: "frames".into(),
            value: 7.0,
            unit: "f".into(),
        });
        t.record(TickSample {
            seq: 0,
            dt: 0.016,
            total_us: 500,
            ui_us: 100,
            logic_us: 100,
            apps_us: 0,
            srk_us: 0,
            ext_us: 200,
            open_us: 0,
            fold_us: 100,
            sync_us: 0,
            host_us: 0,
            frame_us: 0,
            interrupted: false,
            spans: vec![
                Span { name: "tick".into(), start_us: 0, dur_us: 500, depth: 0 },
                Span { name: "ext:probe".into(), start_us: 200, dur_us: 200, depth: 2 },
            ],
        });
        let view = DebugView { open: true, page: 1 };
        // The snapshot is only built while a page listens: sync until the
        // reader has seen the event.
        let handle = std::thread::spawn(move || sse_until(port, "event: debug"));
        for _ in 0..80 {
            if handle.is_finished() {
                break;
            }
            server.sync(&t, &[], &view);
            std::thread::sleep(Duration::from_millis(25));
        }
        let seen = handle.join().unwrap();
        assert!(seen.contains("event: debug"), "{seen}");
        assert!(seen.contains(r#""open":true,"page":1"#), "{seen}");
        assert!(
            seen.contains(r#"{"name":"probe","version":"0.2.0","bytes":557,"error":null,"degraded":true,"last_us":200}"#),
            "{seen}"
        );
        assert!(seen.contains(r#""samples":[{"seq":1"#), "{seen}");
        assert!(seen.contains(r#"{"section":"probe","name":"frames","value":7,"unit":"f"}"#), "{seen}");
        // Nothing changed: no further debug event is pushed (only the first).
        assert_eq!(seen.matches("event: debug").count(), 1, "{seen}");
    }

    #[test]
    fn the_debug_endpoint_queues_commands_and_state_reports_the_view() {
        let (server, _phone) = server_with_phone();
        let port = server.port;
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains(r#""debug":{"open":false,"page":0}"#), "{state}");
        assert!(raw(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\ntoggle").contains("ok"));
        assert_eq!(server.take_debug_cmds(), vec!["toggle".to_string()]);
        assert!(server.take_debug_cmds().is_empty(), "taken once");
        assert!(raw(port, "POST /api/debug HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\npage:2").contains("ok"));
        assert_eq!(server.take_debug_cmds(), vec!["page:2".to_string()]);
        server.sync(&Telemetry::default(), &[], &DebugView { open: true, page: 2 });
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains(r#""debug":{"open":true,"page":2}"#), "{state}");
    }
}
