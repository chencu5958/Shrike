//! Local dev server: `http://127.0.0.1:<port>/` for debugging extensions in a
//! browser while the game runs.
//!
//! - `GET /` - the dev page: one canvas runs the extensions in the browser
//!   against a `shrike` shim (same draw ops as the game), the other mirrors
//!   the game's current draw frame live.
//! - `GET /events` - Server-Sent Events: `reload` (extensions changed on
//!   disk), `frame` (the game's draw frame as ops JSON), `state` (extensions,
//!   logs, tick).
//! - `GET /api/state` - the state as JSON.
//! - `GET /ext/<id>` - an extension's built bundle.
//! - `POST /eval` - run JavaScript in the QuickJS runtime, return the result.
//!
//! Local-only (bound to 127.0.0.1). The server runs on its own thread and only
//! shares `Arc<DevShared>` with the tick thread; `/eval` requests are queued
//! and answered by `Engine::tick`.

use crate::debug::Telemetry;
use crate::ui::{DrawCmd, SharedUi, UiFrame};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Port used when `SHRIKE_DEV_PORT` is not set.
pub const DEFAULT_PORT: u16 = 3927;
/// Environment variable that overrides the port (`0` disables the server).
pub const PORT_ENV: &str = "SHRIKE_DEV_PORT";

const PAGE: &str = include_str!("assets/page.html");
const SHIM: &str = include_str!("assets/shim.js");
const DEV_JS: &str = include_str!("assets/dev.js");
/// The layout crate compiled to wasm32-unknown-unknown, so the page lays out
/// with the same Taffy + font metrics as the game.
const LAYOUT_WASM: &[u8] = include_bytes!("assets/shrike_layout.wasm");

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
    exts: Mutex<Vec<DevExt>>,
    logs: Mutex<VecDeque<String>>,
    tick: AtomicU64,
    reload: AtomicU64,
    evals: Mutex<Vec<(String, Sender<String>)>>,
    stop: AtomicBool,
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
    /// thread. Returns the bound port in [`DevServer::port`].
    pub fn start(frame: SharedUi, port: u16) -> Result<Self, String> {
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
            exts: Mutex::new(Vec::new()),
            logs: Mutex::new(VecDeque::new()),
            tick: AtomicU64::new(0),
            reload: AtomicU64::new(0),
            evals: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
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

    /// Copy the snapshot the page shows (extension list, log tail, tick).
    pub fn sync(&self, telemetry: &Telemetry, exts: &[DevExt]) {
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
    }

    /// JavaScript waiting to run in the extension runtime, with a channel for
    /// the answer.
    pub fn take_evals(&self) -> Vec<(String, Sender<String>)> {
        self.shared.evals
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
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
    let Some((method, path, body)) = read_request(&mut stream) else {
        return;
    };
    let path = path.split('?').next().unwrap_or("/").to_string();
    match (method.as_str(), path.as_str()) {
        ("GET", "/") => send(&mut stream, 200, "text/html; charset=utf-8", PAGE.as_bytes()),
        ("GET", "/shim.js") => send(&mut stream, 200, "application/javascript", SHIM.as_bytes()),
        ("GET", "/dev.js") => send(&mut stream, 200, "application/javascript", DEV_JS.as_bytes()),
        ("GET", "/shrike_layout.wasm") => send(&mut stream, 200, "application/wasm", LAYOUT_WASM),
        ("GET", "/api/state") => {
            let json = state_json(&shared, true);
            send(&mut stream, 200, "application/json", json.as_bytes());
        }
        ("GET", "/events") => sse(stream, shared),
        ("GET", p) if p.starts_with("/ext/") => {
            let id = &p["/ext/".len()..];
            let path = shared
                .exts
                .lock()
                .ok()
                .and_then(|exts| exts.iter().find(|e| e.id == id).map(|e| e.path.clone()));
            match path.and_then(|path| std::fs::read(path).ok()) {
                Some(bytes) => send(&mut stream, 200, "application/javascript", &bytes),
                None => send(&mut stream, 404, "text/plain", b"no such extension"),
            }
        }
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
        _ => send(&mut stream, 404, "text/plain", b"not found"),
    }
}

/// Read one HTTP request: method, path (with query) and body.
fn read_request(stream: &mut TcpStream) -> Option<(String, String, String)> {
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
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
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
    Some((method, path, body))
}

fn send(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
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

fn sse(mut stream: TcpStream, shared: Arc<DevShared>) {
    let _ = stream.set_write_timeout(None);
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let mut last_frame = 0u64;
    let mut last_reload = shared.reload.load(Ordering::Relaxed);
    let mut last_state = 0u64;
    let initial = state_json(&shared, true);
    if write_event(&mut stream, "state", &initial).is_err() {
        return;
    }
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
        let (ops, w, h) = frame_ops(&shared);
        let hash = fnv(&ops) ^ ((w.to_bits() as u64) << 32) ^ (h.to_bits() as u64);
        if hash != last_frame {
            last_frame = hash;
            let data = format!("{{\"w\":{w},\"h\":{h},\"ops\":{ops}}}");
            if write_event(&mut stream, "frame", &data).is_err() {
                break;
            }
        }
        let state = state_json(&shared, false);
        let hash = fnv(&state);
        if hash != last_state {
            last_state = hash;
            if write_event(&mut stream, "state", &state).is_err() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// The current draw frame serialised as ops JSON plus its viewport size.
fn frame_ops(shared: &DevShared) -> (String, f32, f32) {
    let Some(ui) = shared.frame.lock().ok().and_then(|slot| slot.clone()) else {
        return ("[]".to_string(), 0.0, 0.0);
    };
    let frame = ui.lock().unwrap_or_else(|e| e.into_inner());
    (ops_json(&frame), frame.width, frame.height)
}

/// `{"tick":..,"viewport":[w,h],"exts":[...],"logs":[...]}`.
fn state_json(shared: &DevShared, with_tick: bool) -> String {
    let mut out = String::from("{");
    if with_tick {
        out.push_str(&format!("\"tick\":{},", shared.tick.load(Ordering::Relaxed)));
    }
    let (_, w, h) = frame_ops(shared);
    out.push_str(&format!("\"viewport\":[{w},{h}],"));
    out.push_str("\"exts\":[");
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
    for (i, cmd) in frame.cmds.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => out.push_str(&format!(
                "{{\"op\":\"rect\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"rad\":{rounding}}}",
                color.r, color.g, color.b, color.a
            )),
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                color,
                rounding,
                thickness,
            } => out.push_str(&format!(
                "{{\"op\":\"outline\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"rad\":{rounding},\"t\":{thickness}}}",
                color.r, color.g, color.b, color.a
            )),
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => out.push_str(&format!(
                "{{\"op\":\"line\",\"x1\":{x1},\"y1\":{y1},\"x2\":{x2},\"y2\":{y2},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"t\":{thickness}}}",
                color.r, color.g, color.b, color.a
            )),
            DrawCmd::GradientRect {
                x,
                y,
                w,
                h,
                from,
                to,
                direction,
                rounding,
            } => out.push_str(&format!(
                "{{\"op\":\"gradient\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h},\"r0\":{},\"g0\":{},\"b0\":{},\"a0\":{},\"r1\":{},\"g1\":{},\"b1\":{},\"a1\":{},\"dir\":{direction},\"rad\":{rounding}}}",
                from.r, from.g, from.b, from.a, to.r, to.g, to.b, to.a
            )),
            DrawCmd::Text {
                x,
                y,
                text,
                size_px,
                color,
                align,
                weight,
                max_width,
            } => out.push_str(&format!(
                "{{\"op\":\"text\",\"x\":{x},\"y\":{y},\"text\":{},\"size\":{size_px},\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"align\":{align},\"weight\":{weight},\"max\":{max_width}}}",
                json_str(text),
                color.r,
                color.g,
                color.b,
                color.a
            )),
            DrawCmd::PushClip { x, y, w, h } => {
                out.push_str(&format!("{{\"op\":\"clip\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}"));
            }
            DrawCmd::PopClip => out.push_str("{\"op\":\"unclip\"}"),
            // Images need the host canvas; the browser mirror skips them.
            DrawCmd::Image { .. } => {}
        }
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

    #[test]
    fn serves_the_page_state_and_bundles() {
        let frame = shared();
        {
            let mut f = frame.lock().unwrap();
            f.width = 1920.0;
            f.height = 1080.0;
        }
        let server = DevServer::start(frame, 0).unwrap();
        let port = server.port;
        let page = raw(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200 OK"), "{page}");
        assert!(page.contains("Shrike Dev"), "page title missing");

        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.contains("\"viewport\":[1920,1080]"), "{state}");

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
        );
        let state = raw(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(
            state.contains(r#""exts":[{"id":"probe","version":"0.1.0","error":null}]"#),
            "{state}"
        );
        let js = raw(port, "GET /ext/probe?t=1 HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(js.contains("shrike.log('hi');"), "{js}");
        assert!(raw(port, "GET /ext/nope HTTP/1.1\r\nHost: x\r\n\r\n").contains("404"));
        let _ = std::fs::remove_file(&bundle);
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
        let json = ops_json(&f);
        assert!(json.contains(r#"{"op":"rect","x":1,"y":2,"w":3,"h":4,"r":1,"g":0.5,"b":0.25,"a":0.75,"rad":5}"#), "{json}");
        assert!(json.contains(r#""text":"say \"hi\"\n""#), "{json}");
        assert!(json.contains(r#"{"op":"clip","x":0,"y":0,"w":50,"h":40}"#), "{json}");
        assert!(json.contains(r#"{"op":"unclip"}"#), "{json}");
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
        let server = DevServer::start(frame, 0).unwrap();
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
}
