//! HTTP for extensions (`shrike.http.fetch`): asynchronous WinHTTP requests.
//!
//! The extension layer (`ext/shim.js`) turns these slots into a Promise: the
//! native side starts a request under an id and keeps its state here, and the
//! shim settles the Promise on a later tick:
//!
//! ```js
//! const r = await shrike.http.fetch("https://example.com/", { headers: { Accept: "text/html" } });
//! r.ok; r.status; r.text(); r.json();
//! ```
//!
//! Every request runs on its own thread (WinHTTP: system proxy settings, TLS,
//! redirects), so a slow server never stalls the game tick. `save: "name"`
//! streams the body into `<cache>/<name>` (the package's
//! `textures/media/cache/` folder) and reports the absolute path in `path`;
//! the body is then not kept in memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Host allowlist of one extension's HTTP access (the manifest's `"net"` block).
#[derive(Clone, Debug, Default)]
pub struct NetPolicy {
    /// Hosts it may talk to: exact names or `*.suffix` wildcards. Empty means
    /// no network at all.
    pub allow: Vec<String>,
}

/// Requests an extension may start per second, and the burst it may save up.
pub const HTTP_RATE_PER_S: f64 = 20.0;
pub const HTTP_BURST: f64 = 40.0;
/// Requests one extension may have in flight at the same time.
pub const HTTP_MAX_IN_FLIGHT: usize = 8;
/// Largest response kept in memory, and largest request body (bytes).
pub const HTTP_MAX_BODY: u64 = 16 * 1024 * 1024;
pub const HTTP_MAX_REQUEST: usize = 1024 * 1024;
/// Largest response saved to disk (`save`).
pub const HTTP_MAX_SAVE: u64 = 256 * 1024 * 1024;

#[derive(Default)]
pub struct Http {
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    next: AtomicU64,
    /// Token buckets per extension: how many requests it may still start.
    usage: Mutex<HashMap<String, Usage>>,
}

struct Usage {
    tokens: f64,
    at: Instant,
}

/// True when `host` is allowed by an allowlist of exact names and `*.suffix`
/// wildcards (`*.example.com` matches `a.example.com` but not `example.com`).
pub fn host_allowed(host: &str, allow: &[String]) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    allow.iter().any(|rule| {
        let r = rule.trim().trim_end_matches('.').to_ascii_lowercase();
        if r.is_empty() {
            return false;
        }
        match r.strip_prefix("*.") {
            Some(suffix) => {
                !suffix.is_empty()
                    && h.len() > suffix.len()
                    && h.ends_with(suffix)
                    && h.as_bytes()[h.len() - suffix.len() - 1] == b'.'
            }
            None => h == r,
        }
    })
}

struct Slot {
    /// The extension that started the request (its in-flight budget).
    ext: String,
    state: Mutex<State>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Pending,
    Done,
    Error,
}

#[derive(Clone, Default)]
struct State {
    phase: Phase,
    ok: bool,
    status: u16,
    size: u64,
    path: String,
    content_type: String,
    error: String,
    body: Vec<u8>,
}

struct Request {
    url: String,
    method: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    save: Option<PathBuf>,
    timeout_ms: u32,
    /// Most response bytes this request may receive.
    max_bytes: u64,
}

impl Http {
    /// Start a request of extension `ext` under `id` (`opts_json`: `{ url,
    /// method, headers, body, save, timeoutMs }`). The host must be in
    /// `policy.allow`; in-flight and rate limits apply per extension. A
    /// previous request with the same id is dropped. Returns the request line
    /// for the audit log (`GET https://host/path`).
    pub fn request(
        &self,
        ext: &str,
        id: &str,
        opts_json: &str,
        cache_dir: Option<&Path>,
        policy: &NetPolicy,
    ) -> Result<String, String> {
        let opts = crate::json::parse(opts_json)
            .map_err(|e| format!("bad http options: {e}"))?;
        let url = opts.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if url.is_empty() {
            return Err("no url".to_string());
        }
        let (host, port, path, secure) = split_url(&url)?;
        if !host_allowed(&host, &policy.allow) {
            return Err(if policy.allow.is_empty() {
                format!(
                    r#"network access is not allowed (add "net": {{"allow": ["{host}"]}} to shrike.ext.json, or grant it in the package's shrike.ini: net = <extension>: {host})"#
                )
            } else {
                format!(
                    "host {host:?} is not in the manifest's net.allow list (or the package's shrike.ini net = <extension>: ... grants)"
                )
            });
        }
        let method = opts
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .trim()
            .to_ascii_uppercase();
        let mut headers = Vec::new();
        if let Some(crate::json::Json::Object(map)) = opts.get("headers") {
            for (k, v) in map {
                if let Some(s) = v.as_str() {
                    headers.push((k.clone(), s.to_string()));
                }
            }
        }
        let body = opts
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .as_bytes()
            .to_vec();
        if body.len() > HTTP_MAX_REQUEST {
            return Err(format!(
                "request body too large ({} bytes, limit {HTTP_MAX_REQUEST})",
                body.len()
            ));
        }
        let save = opts
            .get("save")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| match cache_dir {
                Some(dir) => {
                    std::fs::create_dir_all(dir).map_err(|e| format!("cache folder: {e}"))?;
                    Ok(dir.join(file_name(name)))
                }
                None => Err("no cache folder (extensions folder unknown)".to_string()),
            })
            .transpose()?;
        let timeout_ms = opts
            .get("timeoutMs")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .max(0.0) as u32;

        let key = id.to_string();
        let in_flight = {
            let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            slots
                .values()
                .filter(|s| {
                    s.ext == ext
                        && s.state.lock().unwrap_or_else(|e| e.into_inner()).phase == Phase::Pending
                })
                .count()
        };
        if in_flight >= HTTP_MAX_IN_FLIGHT {
            return Err(format!(
                "too many requests in flight (limit {HTTP_MAX_IN_FLIGHT})"
            ));
        }
        if !self.take_token(ext, Instant::now()) {
            return Err(format!(
                "rate limit: at most {HTTP_RATE_PER_S:.0} requests per second"
            ));
        }

        let slot = Arc::new(Slot {
            ext: ext.to_string(),
            state: Mutex::new(State::default()),
        });
        {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            slots.insert(key, slot.clone());
        }
        self.next.fetch_add(1, Ordering::SeqCst);
        let max_bytes = if save.is_some() { HTTP_MAX_SAVE } else { HTTP_MAX_BODY };
        let req = Request {
            url,
            method: method.clone(),
            headers,
            body,
            save,
            timeout_ms,
            max_bytes,
        };
        let worker = slot.clone();
        std::thread::Builder::new()
            .name("shrike-http".to_string())
            .spawn(move || {
                let result = perform(&req, &worker);
                let mut st = worker.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(err) = result {
                    st.phase = Phase::Error;
                    st.ok = false;
                    st.error = err;
                    st.body.clear();
                }
            })
            .map_err(|e| format!("spawn http worker: {e}"))?;
        let authority = if port == if secure { 443 } else { 80 } {
            host
        } else {
            format!("{host}:{port}")
        };
        Ok(format!(
            "{method} {}://{authority}{path}",
            if secure { "https" } else { "http" }
        ))
    }

    /// One request from `ext`'s token bucket: false when the bucket is empty.
    fn take_token(&self, ext: &str, now: Instant) -> bool {
        let mut usage = self.usage.lock().unwrap_or_else(|e| e.into_inner());
        let u = usage.entry(ext.to_string()).or_insert_with(|| Usage {
            tokens: HTTP_BURST,
            at: now,
        });
        let dt = now.saturating_duration_since(u.at).as_secs_f64();
        u.at = now;
        u.tokens = (u.tokens + dt * HTTP_RATE_PER_S).min(HTTP_BURST);
        if u.tokens < 1.0 {
            return false;
        }
        u.tokens -= 1.0;
        true
    }

    /// JSON state of `id`, or `""` when there is no such request.
    pub fn state_json(&self, id: &str) -> String {
        let slot = {
            let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            match slots.get(id) {
                Some(slot) => slot.clone(),
                None => return String::new(),
            }
        };
        let st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        let phase = match st.phase {
            Phase::Pending => "pending",
            Phase::Done => "done",
            Phase::Error => "error",
        };
        format!(
            "{{\"state\":\"{phase}\",\"ok\":{},\"status\":{},\"size\":{},\"path\":{},\"type\":{},\"error\":{}}}",
            st.ok,
            st.status,
            st.size,
            jesc(&st.path),
            jesc(&st.content_type),
            jesc(&st.error)
        )
    }

    /// The response body as UTF-8 text (lossy); empty while pending, on error
    /// or when the body went to a file (`save`).
    pub fn text(&self, id: &str) -> String {
        let slot = {
            let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            match slots.get(id) {
                Some(slot) => slot.clone(),
                None => return String::new(),
            }
        };
        let st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.phase == Phase::Done {
            String::from_utf8_lossy(&st.body).into_owned()
        } else {
            String::new()
        }
    }

    /// Forget `id` (a running request finishes on its thread and is dropped).
    pub fn release(&self, id: &str) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
}

/// Quote `s` as a JSON string literal.
fn jesc(s: &str) -> String {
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

/// Turn a `save` name into a plain file name inside the cache folder.
fn file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    let out = out.trim_matches('.').to_string();
    if out.is_empty() {
        "download.bin".to_string()
    } else {
        out
    }
}

/// Split an absolute http(s) URL into (host, port, path+query, secure). The
/// path is percent-escaped where needed.
fn split_url(url: &str) -> Result<(String, u16, String, bool), String> {
    let lower = url.to_ascii_lowercase();
    let (secure, rest) = if lower.starts_with("https://") {
        (true, &url[8..])
    } else if lower.starts_with("http://") {
        (false, &url[7..])
    } else {
        return Err(format!("unsupported url (http/https only): {url}"));
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let authority = match authority.rfind('@') {
        Some(i) => &authority[i + 1..],
        None => authority,
    };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // [ipv6]:port
        match stripped.find(']') {
            Some(i) => {
                let host = &stripped[..i];
                let rest = &stripped[i + 1..];
                let port = rest
                    .strip_prefix(':')
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap_or(if secure { 443 } else { 80 });
                (host.to_string(), port)
            }
            None => return Err(format!("bad url: {url}")),
        }
    } else {
        match authority.rfind(':') {
            Some(i) if authority[i + 1..].chars().all(|c| c.is_ascii_digit()) => {
                let port = authority[i + 1..].parse::<u16>().unwrap_or(if secure { 443 } else { 80 });
                (authority[..i].to_string(), port)
            }
            _ => (authority.to_string(), if secure { 443 } else { 80 }),
        }
    };
    if host.is_empty() {
        return Err(format!("bad url (no host): {url}"));
    }
    let path = if path.is_empty() { "/" } else { path };
    let path = if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    let path = match path.find('#') {
        Some(i) => &path[..i],
        None => &path,
    };
    Ok((host, port, escape_path(path), secure))
}

/// Percent-escape the bytes of a request path that cannot go on the wire as
/// they are (non-ASCII, spaces, controls). An existing `%XX` is left alone.
fn escape_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    for &b in path.as_bytes() {
        let keep = b.is_ascii_graphic() && !matches!(b, b' ' | b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}');
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(windows)]
fn perform(req: &Request, slot: &Slot) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::*;

    let (host, port, path, secure) = split_url(&req.url)?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let host_w = wide(&host);
    let path_w = wide(&path);
    let verb_w = wide(&req.method);

    unsafe {
        let agent_w = wide("ShrikeHttp/0.1");
        let session = WinHttpOpen(
            PCWSTR(agent_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err(format!("WinHttpOpen: {}", windows::Win32::Foundation::GetLastError().0));
        }
        let timeout = if req.timeout_ms > 0 { req.timeout_ms as i32 } else { 20000 };
        let _ = WinHttpSetTimeouts(session, 8000, 8000, timeout, timeout);

        let result = (|| -> Result<(), String> {
            let conn = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0);
            if conn.is_null() {
                return Err(format!("connect {host}: {}", windows::Win32::Foundation::GetLastError().0));
            }
            let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let request = WinHttpOpenRequest(
                conn,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if request.is_null() {
                let _ = WinHttpCloseHandle(conn);
                return Err(format!("open request: {}", windows::Win32::Foundation::GetLastError().0));
            }

            let outcome = (|| -> Result<(), String> {
                let mut header_w: Vec<u16> = Vec::new();
                if !req.headers.is_empty() {
                    let text: String = req
                        .headers
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}\r\n"))
                        .collect();
                    header_w = text.encode_utf16().collect();
                }
                let headers = if header_w.is_empty() { None } else { Some(header_w.as_slice()) };
                let body_len = req.body.len() as u32;
                let body_ptr = if body_len > 0 { Some(req.body.as_ptr() as *const core::ffi::c_void) } else { None };
                WinHttpSendRequest(request, headers, body_ptr, body_len, body_len, 0)
                    .map_err(|e| format!("send: {e}"))?;
                WinHttpReceiveResponse(request, std::ptr::null_mut())
                    .map_err(|e| format!("receive: {e}"))?;

                let mut status: u32 = 0;
                let mut len: u32 = 4;
                if WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                    &mut len,
                    std::ptr::null_mut(),
                )
                .is_ok()
                {
                    slot.state.lock().unwrap_or_else(|e| e.into_inner()).status = status as u16;
                }

                // Content-Type: a fixed buffer is plenty for a MIME type.
                let mut ct_buf = [0u16; 128];
                let mut ct_len: u32 = (ct_buf.len() * 2) as u32;
                if WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_CONTENT_TYPE,
                    PCWSTR::null(),
                    Some(ct_buf.as_mut_ptr() as *mut core::ffi::c_void),
                    &mut ct_len,
                    std::ptr::null_mut(),
                )
                .is_ok()
                {
                    let chars = (ct_len as usize / 2).min(ct_buf.len());
                    let ct: String =
                        String::from_utf16_lossy(&ct_buf[..chars]).trim_end_matches('\x00').to_string();
                    slot.state.lock().unwrap_or_else(|e| e.into_inner()).content_type = ct;
                }

                // A saved body goes to "<name>.part" first and is renamed once
                // the whole body arrived, so a half download is never played.
                let mut file: Option<(std::fs::File, PathBuf, PathBuf)> = None;
                if let Some(final_path) = &req.save {
                    let part = final_path.with_extension(format!(
                        "{}part",
                        final_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| format!("{e}."))
                            .unwrap_or_default()
                    ));
                    let f = std::fs::File::create(&part).map_err(|e| format!("create {}: {e}", part.display()))?;
                    file = Some((f, part, final_path.clone()));
                }

                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut avail: u32 = 0;
                    WinHttpQueryDataAvailable(request, &mut avail).map_err(|e| format!("read: {e}"))?;
                    if avail == 0 {
                        break;
                    }
                    let want = avail.min(buf.len() as u32);
                    let mut got: u32 = 0;
                    WinHttpReadData(request, buf.as_mut_ptr() as *mut core::ffi::c_void, want, &mut got)
                        .map_err(|e| format!("read: {e}"))?;
                    if got == 0 {
                        break;
                    }
                    let chunk = &buf[..got as usize];
                    {
                        let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                        if st.size + got as u64 > req.max_bytes {
                            return Err(format!(
                                "response too large (limit {} bytes)",
                                req.max_bytes
                            ));
                        }
                        st.size += got as u64;
                        if let Some((_, _, _)) = &file {
                        } else {
                            st.body.extend_from_slice(chunk);
                        }
                    }
                    if let Some((f, _, _)) = &mut file {
                        use std::io::Write;
                        f.write_all(chunk).map_err(|e| format!("write: {e}"))?;
                    }
                }

                if let Some((f, part, final_path)) = file {
                    drop(f);
                    std::fs::rename(&part, &final_path).map_err(|e| {
                        let _ = std::fs::remove_file(&part);
                        format!("rename to {}: {e}", final_path.display())
                    })?;
                    let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.path = final_path.to_string_lossy().into_owned();
                }
                Ok(())
            })();

            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(conn);
            outcome
        })();

        let _ = WinHttpCloseHandle(session);
        result?;
    }

    let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    st.ok = (200..400).contains(&st.status);
    st.phase = Phase::Done;
    if !st.ok && st.error.is_empty() {
        st.error = format!("http {}", st.status);
    }
    Ok(())
}

#[cfg(not(windows))]
fn perform(_req: &Request, _slot: &Slot) -> Result<(), String> {
    Err("HTTP is only implemented on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The allowlist the tests use for a server on 127.0.0.1.
    fn local() -> NetPolicy {
        NetPolicy { allow: vec!["127.0.0.1".to_string()] }
    }

    #[test]
    fn splits_urls_into_host_port_path_and_scheme() {
        assert_eq!(
            split_url("https://example.com/api/search?x=1").unwrap(),
            ("example.com".to_string(), 443, "/api/search?x=1".to_string(), true)
        );
        assert_eq!(
            split_url("http://127.0.0.1:8080").unwrap(),
            ("127.0.0.1".to_string(), 8080, "/".to_string(), false)
        );
        assert_eq!(
            split_url("https://a.b/c d?q=周").unwrap().2,
            "/c%20d?q=%E5%91%A8"
        );
        assert!(split_url("ftp://x/").is_err());
        assert!(split_url("https:///nohost").is_err());
    }

    #[test]
    fn save_names_stay_plain_file_names() {
        assert_eq!(file_name("../x/y.mp3"), "_x_y.mp3");
        assert_eq!(file_name("song_1.mp3"), "song_1.mp3");
        assert_eq!(file_name(".."), "download.bin");
    }

    #[test]
    fn releases_drop_the_slot() {
        let http = Http::default();
        http.release("nope");
        assert_eq!(http.state_json("nope"), "");
        assert_eq!(http.text("nope"), "");
    }

    #[cfg(windows)]
    #[test]
    fn a_local_get_returns_text_and_saves_a_file() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let body: &[u8] = if req.starts_with("GET /hello") { b"hello shrike" } else { b"ID3-audio-bytes" };
                let head = format!(
                    "HTTP/1.1 200 OK
Content-Type: text/plain
Content-Length: {}
Connection: close

",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body);
            }
        });
        let wait = |http: &Http, id: &str| -> String {
            let start = std::time::Instant::now();
            loop {
                let st = http.state_json(id);
                if st.contains("\"state\":\"done\"") || st.contains("\"state\":\"error\"") || start.elapsed() > std::time::Duration::from_secs(10) {
                    return st;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };

        let http = Http::default();
        let line = http
            .request("test", "t", &format!("{{\"url\":\"http://127.0.0.1:{port}/hello\"}}"), None, &local())
            .unwrap();
        assert_eq!(line, format!("GET http://127.0.0.1:{port}/hello"));
        let st = wait(&http, "t");
        assert!(st.contains("\"ok\":true"), "state: {st}");
        assert!(st.contains("\"status\":200"), "state: {st}");
        assert_eq!(http.text("t"), "hello shrike");

        let dir = std::env::temp_dir().join(format!("shrike-http-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        http.request(
            "test",
            "f",
            &format!("{{\"url\":\"http://127.0.0.1:{port}/song.mp3\",\"save\":\"song.mp3\"}}"),
            Some(&dir),
            &local(),
        )
        .unwrap();
        let st = wait(&http, "f");
        assert!(st.contains("\"ok\":true"), "state: {st}");
        assert!(st.contains("song.mp3"), "state: {st}");
        assert_eq!(std::fs::read(dir.join("song.mp3")).unwrap(), b"ID3-audio-bytes");
        assert!(http.text("f").is_empty(), "saved bodies are not kept in memory");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = server.join();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs the internet"]
    fn a_live_request_returns_a_page() {
        let http = Http::default();
        http.request(
            "test",
            "s",
            r#"{"url":"https://example.com/","headers":{"User-Agent":"Mozilla/5.0"}}"#,
            None,
            &NetPolicy { allow: vec!["example.com".to_string()] },
        )
        .unwrap();
        let start = std::time::Instant::now();
        loop {
            let st = http.state_json("s");
            if st.contains("\"state\":\"done\"") || st.contains("\"state\":\"error\"") || start.elapsed() > std::time::Duration::from_secs(20) {
                println!("{st}");
                assert!(st.contains("\"ok\":true"), "{st}");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let body = http.text("s");
        println!("{} bytes: {}", body.len(), &body[..body.len().min(120)]);
        assert!(body.contains("Example Domain"), "example page");
    }

    /// The download round trip without the internet: a local server serves a
    /// one-second 440 Hz WAV tone, `shrike.http` saves it and rodio decodes
    /// the saved file.
    #[cfg(windows)]
    #[test]
    fn a_downloaded_audio_file_decodes() {
        use std::io::{Read, Write};
        let wav: Vec<u8> = {
            let rate = 22050u32;
            let samples = rate;
            let data = samples * 2;
            let mut out = Vec::with_capacity(44 + data as usize);
            out.extend_from_slice(b"RIFF");
            out.extend_from_slice(&(36 + data).to_le_bytes());
            out.extend_from_slice(b"WAVEfmt ");
            out.extend_from_slice(&16u32.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes()); // PCM
            out.extend_from_slice(&1u16.to_le_bytes()); // mono
            out.extend_from_slice(&rate.to_le_bytes());
            out.extend_from_slice(&(rate * 2).to_le_bytes());
            out.extend_from_slice(&2u16.to_le_bytes());
            out.extend_from_slice(&16u16.to_le_bytes());
            out.extend_from_slice(b"data");
            out.extend_from_slice(&data.to_le_bytes());
            for i in 0..samples {
                let v = ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / rate as f32).sin() * 8000.0) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
            out
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = wav.clone();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        });
        let dir = std::env::temp_dir().join(format!("shrike-http-audio-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let http = Http::default();
        http.request(
            "test",
            "a",
            &format!("{{\"url\":\"http://127.0.0.1:{port}/tone.wav\",\"save\":\"tone.wav\"}}"),
            Some(&dir),
            &local(),
        )
        .unwrap();
        let start = std::time::Instant::now();
        let st = loop {
            let st = http.state_json("a");
            if st.contains("\"state\":\"done\"") || st.contains("\"state\":\"error\"") || start.elapsed() > std::time::Duration::from_secs(10) {
                break st;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(st.contains("\"ok\":true"), "state: {st}");
        let path = dir.join("tone.wav");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), wav.len() as u64);
        let d = rodio::Decoder::try_from(std::fs::File::open(&path).unwrap());
        assert!(d.is_ok(), "saved audio: {:?}", d.err());
        let d = d.unwrap();
        use rodio::Source;
        assert!(d.sample_rate().get() > 0);
        assert!(d.channels().get() > 0);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_request_needs_a_url() {
        let http = Http::default();
        assert!(http.request("test", "x", "{}", None, &NetPolicy::default()).is_err());
        assert_eq!(http.state_json("x"), "");
    }
    #[test]
    fn hosts_are_checked_against_the_allowlist() {
        let allow = vec!["music.163.com".to_string(), "*.example.com".to_string()];
        assert!(host_allowed("music.163.com", &allow));
        assert!(host_allowed("MUSIC.163.com", &allow));
        assert!(host_allowed("a.example.com", &allow));
        assert!(host_allowed("a.b.example.com", &allow));
        assert!(!host_allowed("example.com", &allow), "*. does not cover the apex");
        assert!(!host_allowed("evilexample.com", &allow));
        assert!(!host_allowed("music.163.com.evil.net", &allow));
        assert!(!host_allowed("music.163.com", &[]), "no net block: no network");
    }

    #[test]
    fn a_request_outside_the_allowlist_is_refused() {
        let http = Http::default();
        let url = r#"{"url":"https://music.163.com/api"}"#;
        let err = http.request("ext", "1", url, None, &NetPolicy::default()).unwrap_err();
        assert!(err.contains("network access is not allowed"), "{err}");
        let only = NetPolicy { allow: vec!["example.com".to_string()] };
        let err = http.request("ext", "1", url, None, &only).unwrap_err();
        assert!(err.contains("not in the manifest's net.allow list"), "{err}");
        assert!(http.request("ext", "1", r#"{"url":"ftp://example.com/x"}"#, None, &only).is_err());
        let big = "x".repeat(HTTP_MAX_REQUEST + 1);
        let err = http
            .request("ext", "1", &format!(r#"{{"url":"https://example.com/","body":"{big}"}}"#), None, &only)
            .unwrap_err();
        assert!(err.contains("request body too large"), "{err}");
    }

    /// A server that accepts connections and never answers, so the requests
    /// stay in flight.
    #[cfg(windows)]
    #[test]
    fn in_flight_requests_are_capped_per_extension() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            let mut held = Vec::new();
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => held.push(s),
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
            }
            drop(held);
        });
        let http = Http::default();
        let opts = format!(r#"{{"url":"http://127.0.0.1:{port}/x"}}"#);
        for i in 0..HTTP_MAX_IN_FLIGHT {
            http.request("ext", &format!("r{i}"), &opts, None, &local()).unwrap();
        }
        let err = http.request("ext", "r9", &opts, None, &local()).unwrap_err();
        assert!(err.contains("in flight"), "{err}");
        // Another extension has its own budget.
        http.request("other", "r0", &opts, None, &local()).unwrap();
        stop.store(true, Ordering::SeqCst);
        let _ = server.join();
    }

    #[test]
    fn the_token_bucket_caps_the_rate_and_refills() {
        let http = Http::default();
        let t0 = Instant::now();
        for _ in 0..HTTP_BURST as usize {
            assert!(http.take_token("ext", t0));
        }
        assert!(!http.take_token("ext", t0), "the burst is spent");
        // 200 ms later: HTTP_RATE_PER_S / 5 more tokens.
        let later = t0 + std::time::Duration::from_millis(200);
        let refill = (HTTP_RATE_PER_S * 0.2).floor() as usize;
        for _ in 0..refill {
            assert!(http.take_token("ext", later));
        }
        assert!(!http.take_token("ext", later));
        // Another extension has its own bucket.
        assert!(http.take_token("other", t0));
    }
}
