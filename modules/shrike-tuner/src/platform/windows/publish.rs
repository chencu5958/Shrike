//! Publishing our own media sessions (the game's music apps playing in
//! Shrike) — one helper exe process per app.
//!
//! The session is owned by a helper exe (`shrike_media.exe`): its process
//! name, icon and AUMID decide what the Windows media flyout shows. The
//! process AUMID (`SetCurrentProcessExplicitAppUserModelID`) can only be set
//! once per process, so each app that publishes gets its own helper process
//! (started with its name as the second argument) and rebrands itself
//! exactly once — two apps publishing show as two flyout entries.
//!
//! Handshake: a helper binds the first free port in `47653..=47699` and
//! writes `%TEMP%\shrike-tuner\control-<slug>` with the port and a one-run
//! token; every request must carry that token, so other users' processes
//! cannot drive or read a helper. On this side the client re-reads the
//! control file before every connection, so a restarted helper is picked up
//! at once; `poll_buttons` scans every `control-*` file, because several
//! helpers can be up at once (one per app).
//!
//! The helper is started on demand with the module's process id as its
//! first argument (`watch_parent` waits on that exact handle instead of
//! guessing the parent from a process snapshot, which races PID reuse) and
//! removes its control file when that parent goes away.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, TranslateMessage,
    LoadIconW, MSG, PM_REMOVE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WS_VISIBLE, IDI_APPLICATION,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

use crate::module::command::Update;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[link(name = "api-ms-win-core-winrt-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn RoGetActivationFactory(class_id: *mut c_void, iid: *const Guid, factory: *mut *mut c_void) -> i32;
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(source: *const u16, length: u32, string: *mut *mut c_void) -> i32;
    fn WindowsDeleteString(string: *mut c_void) -> i32;
}

static BUTTONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static UPDATES: Mutex<Vec<Update>> = Mutex::new(Vec::new());

const IID_SMTC_INTEROP: GUID = GUID::from_u128(0xddb0472d_c911_4a1f_86d9_dc3d71a95f5a);
const IID_SMTC: GUID = GUID::from_u128(0x99fa3ff4_1742_42a6_902e_087d41f965ec);

/// The first port a helper tries; 63 more follow.
pub const PORT: u16 = 47653;

/// The control-file name for one app (`media` when the app name is empty):
/// only ASCII alphanumerics survive, so a file name is always safe.
pub fn slug_of(app: &str) -> String {
    let slug: String = app.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if slug.is_empty() {
        "media".to_string()
    } else {
        slug.to_ascii_lowercase()
    }
}

fn control_path(slug: &str) -> std::path::PathBuf {
    std::env::temp_dir()
        .join("shrike-tuner")
        .join(format!("control-{slug}.json"))
}

fn control(slug: &str) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(control_path(slug)).ok()?;
    let json = shrike_common::json::parse(text.trim()).ok()?;
    let port = json.get("port")?.as_f64()? as u16;
    let token = json.get("token")?.as_str()?.to_string();
    if port == 0 || token.is_empty() {
        return None;
    }
    Some((port, token))
}

fn button_name(button: windows::Media::SystemMediaTransportControlsButton) -> String {
    use windows::Media::SystemMediaTransportControlsButton as B;
    match button {
        B::Play => "play",
        B::Pause => "pause",
        B::Stop => "stop",
        B::Next => "next",
        B::Previous => "previous",
        _ => "unknown",
    }
    .to_string()
}

/// Creates the session on a hidden window of our own (not the game's).
pub fn create_session() -> Result<SystemMediaTransportControls, String> {
    let class: Vec<u16> = "ShrikeTunerSmtc\0".encode_utf16().collect();
    let title: Vec<u16> = "Shrike Tuner\0".encode_utf16().collect();
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let hinstance = HINSTANCE(instance.0);
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hIcon: icon,
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_VISIBLE,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinstance),
            None::<*const c_void>,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    let name: Vec<u16> = "Windows.Media.SystemMediaTransportControls".encode_utf16().collect();
    let mut class_id: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { WindowsCreateString(name.as_ptr(), name.len() as u32, &mut class_id) };
    if hr < 0 {
        return Err(format!("WindowsCreateString failed (0x{:08X})", hr as u32));
    }
    let mut factory: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        RoGetActivationFactory(class_id, &IID_SMTC_INTEROP as *const _ as *const Guid, &mut factory)
    };
    unsafe { WindowsDeleteString(class_id) };
    if hr < 0 || factory.is_null() {
        return Err(format!("RoGetActivationFactory(interop) failed (0x{:08X})", hr as u32));
    }
    let mut raw: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        let vtable = *(factory as *const *const *const c_void);
        let slot: *const c_void = *vtable.add(6);
        let get_for_window: unsafe extern "system" fn(*mut c_void, HWND, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(slot);
        get_for_window(factory, hwnd, &IID_SMTC, &mut raw)
    };
    if hr < 0 || raw.is_null() {
        return Err(format!("GetForWindow failed (0x{:08X})", hr as u32));
    }
    let sm = unsafe { SystemMediaTransportControls::from_raw(raw) };
    let _ = sm.SetIsEnabled(true);
    let _ = sm.SetIsPlayEnabled(true);
    let _ = sm.SetIsPauseEnabled(true);
    let _ = sm.SetIsStopEnabled(true);
    let _ = sm.SetIsNextEnabled(true);
    let _ = sm.SetIsPreviousEnabled(true);
    let _ = sm.ButtonPressed(&TypedEventHandler::new(
        |_, args: windows::core::Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
            if let Some(args) = args.as_ref()
                && let Ok(button) = args.Button()
            {
                let name = button_name(button);
                log(&format!("button: {name}"));
                if let Ok(mut queue) = BUTTONS.lock() {
                    queue.push(name);
                }
            }
            Ok(())
        },
    ));
    Ok(sm)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn apply(sm: &SystemMediaTransportControls, update: &Update) -> Result<(), String> {
    let updater = sm.DisplayUpdater().map_err(|e| e.to_string())?;
    updater.SetType(MediaPlaybackType::Music).map_err(|e| e.to_string())?;
    let music = updater.MusicProperties().map_err(|e| e.to_string())?;
    music.SetTitle(&HSTRING::from(update.title.as_str())).map_err(|e| e.to_string())?;
    music.SetArtist(&HSTRING::from(update.artist.as_str())).map_err(|e| e.to_string())?;
    music.SetAlbumTitle(&HSTRING::from(update.album.as_str())).map_err(|e| e.to_string())?;
    if !update.cover.is_empty()
        && let Ok(uri) = windows::Foundation::Uri::CreateUri(&HSTRING::from(update.cover.as_str()))
        && let Ok(thumb) = windows::Storage::Streams::RandomAccessStreamReference::CreateFromUri(&uri)
    {
        let _ = updater.SetThumbnail(&thumb);
    }
    updater.Update().map_err(|e| e.to_string())?;
    let state = match update.status.as_str() {
        "playing" => MediaPlaybackStatus::Playing,
        "stopped" => MediaPlaybackStatus::Stopped,
        _ => MediaPlaybackStatus::Paused,
    };
    sm.SetPlaybackStatus(state).map_err(|e| e.to_string())?;
    let span = |ms: i64| windows::Foundation::TimeSpan { Duration: ms.max(0) * 10_000 };
    let timeline = SystemMediaTransportControlsTimelineProperties::new().map_err(|e| e.to_string())?;
    timeline.SetStartTime(span(0)).map_err(|e| e.to_string())?;
    timeline.SetMinSeekTime(span(0)).map_err(|e| e.to_string())?;
    timeline.SetPosition(span(update.position_ms)).map_err(|e| e.to_string())?;
    timeline.SetEndTime(span(update.duration_ms)).map_err(|e| e.to_string())?;
    timeline.SetMaxSeekTime(span(update.duration_ms)).map_err(|e| e.to_string())?;
    sm.UpdateTimelineProperties(&timeline).map_err(|e| e.to_string())?;
    Ok(())
}

// ------------------------------------------------------------- module side

fn update_json(update: &Update) -> String {
    let mut map = std::collections::BTreeMap::new();
    let mut put = |k: &str, v: shrike_common::json::Json| {
        map.insert(k.to_string(), v);
    };
    put("title", shrike_common::json::Json::Str(update.title.clone()));
    put("artist", shrike_common::json::Json::Str(update.artist.clone()));
    put("album", shrike_common::json::Json::Str(update.album.clone()));
    put("status", shrike_common::json::Json::Str(update.status.clone()));
    put("position_ms", shrike_common::json::Json::Number(update.position_ms as f64));
    put("duration_ms", shrike_common::json::Json::Number(update.duration_ms as f64));
    put("cover", shrike_common::json::Json::Str(update.cover.clone()));
    put("app", shrike_common::json::Json::Str(update.app.clone()));
    shrike_common::json::stringify(&shrike_common::json::Json::Object(map))
}

/// One request to the helper behind `slug`: `payload` (a JSON object) plus a
/// newline; the reply is a JSON object line. Both sides get timeouts so a
/// stuck peer can never hold the other up.
fn request(payload: &str, slug: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::SocketAddr;
    let (port, token) = control(slug).ok_or("no control file for this helper")?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500))
        .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_millis(1000)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(std::time::Duration::from_millis(500)))
        .map_err(|e| e.to_string())?;
    let mut map = match shrike_common::json::parse(payload) {
        Ok(shrike_common::json::Json::Object(map)) => map,
        _ => std::collections::BTreeMap::new(),
    };
    map.insert("token".to_string(), shrike_common::json::Json::Str(token));
    let mut line = shrike_common::json::stringify(&shrike_common::json::Json::Object(map));
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    reader.read_line(&mut reply).map_err(|e| e.to_string())?;
    if reply.trim().is_empty() {
        return Err("the media helper closed without a reply".to_string());
    }
    Ok(reply.trim().to_string())
}

fn buttons_of(reply: &str) -> Result<Vec<String>, String> {
    let json = shrike_common::json::parse(reply).map_err(|e| e.to_string())?;
    let map = match json {
        shrike_common::json::Json::Object(map) => map,
        _ => return Err("the media helper sent a non-object reply".to_string()),
    };
    if let Some(shrike_common::json::Json::Str(message)) = map.get("error") {
        return Err(message.clone());
    }
    let mut buttons = Vec::new();
    if let Some(shrike_common::json::Json::Array(list)) = map.get("buttons") {
        for item in list {
            if let Some(name) = item.as_str() {
                buttons.push(name.to_string());
            }
        }
    }
    Ok(buttons)
}

/// Publishes one update to the helper of `update.app` (each app has its own
/// helper process and so its own flyout identity) and returns the buttons
/// its reply carried. Runs on the worker thread, so the short retry here
/// never stalls the game: the helper may not be up yet (it is started on
/// demand).
pub fn publish(update: &Update) -> Result<Vec<String>, String> {
    let slug = slug_of(&update.app);
    let payload = update_json(update);
    match request(&payload, &slug) {
        Ok(reply) => buttons_of(&reply),
        Err(first) => {
            spawn_helper(&update.app);
            let mut last = first;
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                match request(&payload, &slug) {
                    Ok(reply) => return buttons_of(&reply),
                    Err(e) => last = e,
                }
            }
            Err(format!("the media helper did not come up: {last}"))
        }
    }
}

/// The buttons every running helper has queued since the last poll: one
/// poll per `control-*` file, merged (the flyout buttons ride whichever
/// helper the app published through). No helper, no buttons — and no spawn
/// attempt: polling must stay cheap when publishing has never been used.
pub fn poll_buttons() -> Vec<String> {
    let dir = std::env::temp_dir().join("shrike-tuner");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut buttons = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(slug) = name.strip_prefix("control-").and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        let Ok(reply) = request(r#"{"poll":true}"#, slug) else {
            continue;
        };
        if let Ok(list) = buttons_of(&reply) {
            buttons.extend(list);
        }
    }
    buttons
}

/// The helper exe's path: next to the module DLL.
fn helper_path() -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    let mut hmod = HMODULE::default();
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            windows::core::PCWSTR(helper_path as *const u16),
            &mut hmod,
        )
    };
    ok.ok()?;
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(Some(hmod), &mut buf) };
    if len == 0 {
        return None;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
    path.parent().map(|dir| dir.join("shrike_media.exe"))
}

/// Starts one helper process for `app`, with the module process's id (so
/// `watch_parent` can wait on the right process without racing PID reuse)
/// and the app name (so the helper sets its own AUMID exactly once).
fn spawn_helper(app: &str) {
    if let Some(path) = helper_path() {
        let _ = std::process::Command::new(path)
            .arg(std::process::id().to_string())
            .arg(app)
            .spawn();
    }
}

// ------------------------------------------------------------- helper side

/// Exits the helper when the process that started it (the game, whose id is
/// the first argument) is gone: the media session must not outlive the host
/// it was started for. Without an argument (a manual start for debugging)
/// there is nothing to watch.
fn watch_parent(slug: &str) {
    let Some(pid) = std::env::args().nth(1).and_then(|s| s.parse::<u32>().ok()) else {
        return;
    };
    let cleanup = control_path(slug);
    let _ = std::thread::Builder::new().name("shrike-media-watch".to_string()).spawn(move || unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Err(_) => {
                // The parent is already gone (or the id is stale): leave.
                let _ = std::fs::remove_file(&cleanup);
                std::process::exit(0);
            }
            Ok(handle) => {
                WaitForSingleObject(handle, INFINITE);
                let _ = CloseHandle(handle);
                // This helper's port is no longer reachable.
                let _ = std::fs::remove_file(&cleanup);
                std::process::exit(0);
            }
        }
    });
}

/// A one-run token binding the control file to this helper run: hashed from
/// the process id and the current time (no crypto wanted — the file lives in
/// the same user's temp dir as everything else the helper touches).
fn make_token() -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in std::process::id().to_le_bytes() {
        mix(byte);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    for byte in nanos.to_le_bytes() {
        mix(byte);
    }
    format!("{hash:016x}")
}

/// Writes the control file the module reads (`{"port":N,"token":"..."}`).
fn write_control(slug: &str, port: u16, token: &str) {
    let dir = std::env::temp_dir().join("shrike-tuner");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut map = std::collections::BTreeMap::new();
    map.insert("port".to_string(), shrike_common::json::Json::Number(port as f64));
    map.insert("token".to_string(), shrike_common::json::Json::Str(token.to_string()));
    let _ = std::fs::write(control_path(slug), shrike_common::json::stringify(&shrike_common::json::Json::Object(map)));
}

/// The thread that owns the window and the session: the helper process is
/// one app's session, created before the socket comes up, so this only
/// pumps the window's messages and applies the queued updates.
fn session_thread() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    let current = create_session();
    match &current {
        Ok(_) => log("session created"),
        Err(e) => log(&format!("create_session failed: {e}")),
    }
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let pending: Vec<Update> = match UPDATES.lock() {
            Ok(mut list) => std::mem::take(&mut *list),
            Err(_) => Vec::new(),
        };
        if let Ok(sm) = &current {
            for update in pending {
                match apply(sm, &update) {
                    Ok(()) => log(&format!("applied: {} - {} [{}]", update.title, update.artist, update.status)),
                    Err(e) => log(&format!("apply failed: {e}")),
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// The shell objects want a single-threaded apartment, so this runs on its own
/// short-lived thread: the helper's main thread must stay out of an STA, since
/// the WinRT session's events and thumbnail reads are delivered through the
/// thread pool (an STA without a message pump never sees them).
///
/// This helper process belongs to exactly one app: its AUMID is set here,
/// once — a process cannot rebrand itself.
fn register_app_identity(app: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let slug: String = app.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let app_id = if slug.is_empty() {
        "Shrike.Media".to_string()
    } else {
        format!("Shrike.Media.{slug}")
    };
    let file_name: String = app
        .chars()
        .map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let lnk = std::path::PathBuf::from(appdata)
        .join(r"Microsoft\Windows\Start Menu\Programs")
        .join(format!("{file_name}.lnk"));
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let exe_w = wide(exe.as_os_str());
    let lnk_w = wide(lnk.as_os_str());
    let name_w: Vec<u16> = app.encode_utf16().chain(std::iter::once(0)).collect();
    let id_w: Vec<u16> = app_id.encode_utf16().chain(std::iter::once(0)).collect();
    let label = format!("identity: {app} ({app_id})");
    let worker = std::thread::Builder::new()
        .name("shrike-media-identity".to_string())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                if let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
                    let _ = link.SetPath(PCWSTR(exe_w.as_ptr()));
                    let _ = link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0);
                    let _ = link.SetDescription(PCWSTR(name_w.as_ptr()));
                    if let Ok(store) = link.cast::<IPropertyStore>() {
                        let key = PROPERTYKEY {
                            fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
                            pid: 5,
                        };
                        let value = PROPVARIANT::from(app_id.as_str());
                        let _ = store.SetValue(&key, &value);
                        let _ = store.Commit();
                    }
                    if let Ok(file) = link.cast::<IPersistFile>() {
                        let _ = file.Save(PCWSTR(lnk_w.as_ptr()), true);
                    }
                }
                let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(PCWSTR(id_w.as_ptr()));
                log(&label);
            }
        });
    if let Ok(worker) = worker {
        let _ = worker.join();
    }
}

/// The helper: one app's media session. Binds the first free port in
/// `PORT..=PORT+63`, writes its control file, then serves the socket — one
/// request per connection, each with timeouts (a silent client must not
/// hold the loop up) and the token check (another user's process must not
/// drive the session).
pub fn serve() {
    // The first argument is the module process's id (watched), the second
    // the app this process belongs to (its AUMID, its control file).
    let app = std::env::args().nth(2).unwrap_or_else(|| "Shrike Media".to_string());
    let slug = slug_of(&app);
    watch_parent(&slug);
    // The session lives on its own thread with a message pump: the window and
    // the WinRT session created from it deliver their events (ButtonPressed)
    // through that thread's queue, so the thread must dispatch messages. The
    // main thread only serves the socket the module talks to.
    if std::thread::Builder::new()
        .name("shrike-media-session".to_string())
        .spawn(session_thread)
        .is_err()
    {
        return;
    }
    register_app_identity(&app);
    let token = make_token();
    let mut listener = None;
    for port in PORT..PORT + 64 {
        match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(bound) => {
                write_control(&slug, port, &token);
                listener = Some(bound);
                break;
            }
            Err(_) => continue,
        }
    }
    let listener = match listener {
        Some(listener) => listener,
        None => {
            log("no port available");
            return;
        }
    };
    use std::io::{BufRead, BufReader, Write};
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(2000)));
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(1000)));
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        });
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let mut out = reader.into_inner();
        let parsed = shrike_common::json::parse(line.trim()).ok();
        let map = match parsed {
            Some(shrike_common::json::Json::Object(map)) => map,
            _ => {
                let _ = out.write_all(b"{\"error\":\"bad request\"}\n");
                continue;
            }
        };
        let sent = map.get("token").and_then(|v| v.as_str()).unwrap_or("");
        if sent != token {
            let _ = out.write_all(b"{\"error\":\"forbidden\"}\n");
            continue;
        }
        // A poll only asks for the buttons; it carries no update.
        if !map.contains_key("poll") {
            let s = |key: &str| {
                map.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
            };
            let n = |key: &str| map.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0) as i64;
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
            log(&format!("publish: {} - {} [{}]", update.title, update.artist, update.status));
            if let Ok(mut queue) = UPDATES.lock() {
                queue.push(update);
            }
        }
        let buttons: Vec<shrike_common::json::Json> = take_buttons()
            .into_iter()
            .map(shrike_common::json::Json::Str)
            .collect();
        let mut reply = std::collections::BTreeMap::new();
        reply.insert("buttons".to_string(), shrike_common::json::Json::Array(buttons));
        let reply = shrike_common::json::stringify(&shrike_common::json::Json::Object(reply));
        let _ = out.write_all((reply + "\n").as_bytes());
    }
}

/// The buttons the system sent since the last call (`play`, `pause`, ...).
pub fn take_buttons() -> Vec<String> {
    match BUTTONS.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(_) => Vec::new(),
    }
}

fn log(message: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("shrike_media.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}
