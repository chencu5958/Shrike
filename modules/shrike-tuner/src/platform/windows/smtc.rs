//! The Windows SMTC side of the Tuner: the system media session (`Windows.Media.Control`,
//! GSMTC) — the same session the Windows media flyout shows for any player.
//!
//! Everything here blocks (`.join()` on the async WinRT calls), so the module
//! calls it from its `shrike-tuner` worker thread only, never from the script
//! thread.

use std::ffi::c_void;
use windows::Foundation::TimeSpan;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IInputStream};
use windows::core::Interface;

use crate::module::command::Command;
use crate::platform::track::Track;

/// Initialises the WinRT apartment of the calling thread (MTA). A thread that
/// already has an apartment keeps it; WinRT works either way.
pub fn init() {
    // RO_INIT_MULTITHREADED = 1. S_OK / S_FALSE (already initialised) / an
    // apartment of another kind: WinRT works either way.
    let _ = unsafe { RoInitialize(1) };
}

/// Raw-dylib WinRT activation: the `windows` crate's own activation path
/// loads the WinRT DLLs with `LoadLibraryExA`, which the SRK audit refuses
/// ("loading other libraries"). These imports link straight to the API set.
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
    fn RoInitialize(inittype: i32) -> i32;
    fn RoGetActivationFactory(
        class_id: *mut c_void,
        iid: *const Guid,
        factory: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(source: *const u16, length: u32, string: *mut *mut c_void) -> i32;
    fn WindowsDeleteString(string: *mut c_void) -> i32;
}

fn manager() -> Result<Manager, String> {
    use windows::Media::Control::IGlobalSystemMediaTransportControlsSessionManagerStatics;
    let class: Vec<u16> =
        "Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager".encode_utf16().collect();
    let mut class_id: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { WindowsCreateString(class.as_ptr(), class.len() as u32, &mut class_id) };
    if hr < 0 {
        return Err(format!("WindowsCreateString failed (0x{:08X})", hr as u32));
    }
    let mut factory: *mut c_void = std::ptr::null_mut();
    let iid = IGlobalSystemMediaTransportControlsSessionManagerStatics::IID;
    let hr = unsafe {
        RoGetActivationFactory(class_id, &iid as *const _ as *const Guid, &mut factory)
    };
    unsafe { WindowsDeleteString(class_id) };
    if hr < 0 || factory.is_null() {
        return Err(format!("RoGetActivationFactory failed (0x{:08X})", hr as u32));
    }
    let statics = unsafe { IGlobalSystemMediaTransportControlsSessionManagerStatics::from_raw(factory) };
    // `RequestAsync` is not exposed on the statics interface by the bindings
    // (the class only has the static method), so call the vtable slot.
    let mut raw: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        let this = statics.as_raw();
        let vtbl = *(this as *const *const windows::Media::Control::IGlobalSystemMediaTransportControlsSessionManagerStatics_Vtbl);
        ((*vtbl).RequestAsync)(this, &mut raw)
    };
    if hr.0 < 0 || raw.is_null() {
        return Err(format!("RequestAsync failed (0x{:08X})", hr.0 as u32));
    }
    let op: windows_future::IAsyncOperation<Manager> = unsafe { windows::core::Interface::from_raw(raw) };
    op.join().map_err(|e| e.to_string())
}

fn text(value: windows::core::Result<windows::core::HSTRING>) -> String {
    value.map(|s| s.to_string_lossy()).unwrap_or_default()
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Playing => "playing",
        Status::Paused => "paused",
        Status::Stopped => "stopped",
        Status::Changing => "changing",
        Status::Opened => "opened",
        Status::Closed => "closed",
        _ => "unknown",
    }
}

fn millis(span: TimeSpan) -> i64 {
    // TimeSpan is in 100 ns ticks.
    span.Duration / 10_000
}

/// Reads one session: playback state, controls, timeline and the media
/// properties (title / artist / album). With `with_cover` the thumbnail is
/// read too and written to a temp file (only the current session needs one).
fn read(session: &Session, with_cover: bool) -> Track {
    let mut track = Track {
        status: "closed".to_string(),
        ..Track::default()
    };
    track.source = text(session.SourceAppUserModelId());
    if let Ok(info) = session.GetPlaybackInfo() {
        if let Ok(status) = info.PlaybackStatus() {
            track.status = status_name(status).to_string();
        }
        if let Ok(controls) = info.Controls() {
            track.can_play = controls.IsPlayEnabled().unwrap_or(false)
                || controls.IsPauseEnabled().unwrap_or(false);
            track.can_pause = controls.IsPauseEnabled().unwrap_or(false);
            track.can_next = controls.IsNextEnabled().unwrap_or(false);
            track.can_previous = controls.IsPreviousEnabled().unwrap_or(false);
        }
    }
    if let Ok(timeline) = session.GetTimelineProperties() {
        track.position_ms = timeline.Position().map(millis).unwrap_or(0);
        let start = timeline.StartTime().map(millis).unwrap_or(0);
        let end = timeline.EndTime().map(millis).unwrap_or(0);
        track.duration_ms = (end - start).max(0);
    }
    track.can_seek = track.duration_ms > 0;
    if let Ok(props) = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
        track.title = text(props.Title());
        track.artist = text(props.Artist());
        track.album = text(props.AlbumTitle());
        if with_cover {
            track.cover = cover(&props, &track).unwrap_or_default();
        }
    }
    track
}

/// The session's thumbnail (cover art) as bytes: `(bytes, mime)`.
fn thumbnail(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<(Vec<u8>, String)> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let mime = stream.ContentType().map(|s| s.to_string_lossy()).unwrap_or_default();
    let input: IInputStream = stream.cast().ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0u8; size];
    reader.ReadBytes(&mut bytes).ok()?;
    Some((bytes, mime))
}

/// Writes the cover to a temp file named after what it shows, so the same
/// track keeps the same path (the phone decodes a picture once per path).
/// Returns the path, or "" when the session has no thumbnail.
fn cover(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    track: &Track,
) -> Option<String> {
    let (bytes, mime) = thumbnail(props)?;
    let ext = if mime.contains("png") {
        "png"
    } else if mime.contains("gif") {
        "gif"
    } else if mime.contains("bmp") {
        "bmp"
    } else {
        "jpg"
    };
    let key = format!("{}|{}|{}|{}|{ext}", track.source, track.title, track.artist, track.album);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let dir = std::env::temp_dir().join("shrike-tuner");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("cover-{hash:016x}.{ext}"));
    if !path.is_file() {
        std::fs::write(&path, &bytes).ok()?;
    }
    Some(path.to_string_lossy().to_string())
}

/// The current session (what the Windows flyout shows) and every session the
/// system has.
pub fn snapshot() -> Result<(Track, Vec<Track>), String> {
    let manager = manager()?;
    let current = match manager.GetCurrentSession() {
        Ok(session) => read(&session, true),
        Err(_) => Track::default(),
    };
    let mut sessions = Vec::new();
    if let Ok(list) = manager.GetSessions() {
        for session in list {
            sessions.push(read(&session, false));
        }
    }
    Ok((current, sessions))
}

/// Carries out a transport command on the current session. `Ok(accepted)`
/// tells whether the player took it.
pub fn apply(command: &Command) -> Result<bool, String> {
    let manager = manager()?;
    let session = manager.GetCurrentSession().map_err(|e| e.to_string())?;
    let op = match command {
        Command::Play => session.TryPlayAsync(),
        Command::Pause => session.TryPauseAsync(),
        Command::Toggle => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
        Command::Previous => session.TrySkipPreviousAsync(),
        // The API takes the position in 100 ns ticks.
        Command::Seek(ms) => session.TryChangePlaybackPositionAsync(ms * 10_000),
    }
    .map_err(|e| e.to_string())?;
    op.join().map_err(|e| e.to_string())
}

// ---- publishing our own session (Shrike Music playing in the game) --------

use std::sync::Mutex;
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::core::{GUID, HSTRING};

/// Buttons the system sent to our session since the last `controls` call.
static BUTTONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Our session, created on the first `publish`.
static CONTROLS: Mutex<Option<SystemMediaTransportControls>> = Mutex::new(None);

/// `ISystemMediaTransportControlsInterop` and `ISystemMediaTransportControls`.
const IID_SMTC_INTEROP: GUID = GUID::from_u128(0xddb0472d_c911_4a1f_86d9_dc3d71a95f5a);
const IID_SMTC: GUID = GUID::from_u128(0x99fa3ff4_1742_42a6_902e_087d41f965ec);

fn button_name(button: windows::Media::SystemMediaTransportControlsButton) -> String {
    use windows::Media::SystemMediaTransportControlsButton as B;
    match button {
        B::Play => "play",
        B::Pause => "pause",
        B::Stop => "stop",
        B::Next => "next",
        B::Previous => "previous",
        B::FastForward => "fast_forward",
        B::Rewind => "rewind",
        _ => "unknown",
    }
    .to_string()
}

/// Creates the session for the game's window (`GetForWindow` through the
/// interop factory; the `windows` crate only exposes the UWP
/// `GetForCurrentView`).
fn create_session() -> Result<SystemMediaTransportControls, String> {
    let hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if hwnd.0.is_null() {
        return Err("tuner: no foreground window".to_string());
    }
    let class: Vec<u16> = "Windows.Media.SystemMediaTransportControls".encode_utf16().collect();
    let mut class_id: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { WindowsCreateString(class.as_ptr(), class.len() as u32, &mut class_id) };
    if hr < 0 {
        return Err(format!("WindowsCreateString failed (0x{:08X})", hr as u32));
    }
    let mut factory: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { RoGetActivationFactory(class_id, &IID_SMTC_INTEROP as *const _ as *const Guid, &mut factory) };
    unsafe { WindowsDeleteString(class_id) };
    if hr < 0 || factory.is_null() {
        return Err(format!("RoGetActivationFactory(interop) failed (0x{:08X})", hr as u32));
    }
    let mut raw: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        let vtable = *(factory as *const *const c_void);
        let get_for_window: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> i32 =
            { let slot: *const c_void = *vtable.add(6); std::mem::transmute(slot) };
        get_for_window(factory, hwnd.0, &IID_SMTC, &mut raw)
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
            if let Some(args) = args.as_ref() {
                if let Ok(button) = args.Button() {
                    if let Ok(mut queue) = BUTTONS.lock() {
                        queue.push(button_name(button));
                    }
                }
            }
            Ok(())
        },
    ));
    Ok(sm)
}

/// Publishes Shrike Music's state as the system's media session (the Windows
/// media flyout, the keyboard media keys, and the Tuner app's own `now`).
/// `status`: "playing" | "paused" | "stopped".
pub fn publish(
    title: &str,
    artist: &str,
    album: &str,
    status: &str,
    position_ms: i64,
    duration_ms: i64,
) -> Result<(), String> {
    let mut guard = CONTROLS.lock().map_err(|_| "tuner: the session is locked".to_string())?;
    if guard.is_none() {
        *guard = Some(create_session()?);
    }
    let sm = guard.as_ref().unwrap();
    let updater = sm.DisplayUpdater().map_err(|e| e.to_string())?;
    updater.SetType(MediaPlaybackType::Music).map_err(|e| e.to_string())?;
    let music = updater.MusicProperties().map_err(|e| e.to_string())?;
    music.SetTitle(&HSTRING::from(title)).map_err(|e| e.to_string())?;
    music.SetArtist(&HSTRING::from(artist)).map_err(|e| e.to_string())?;
    music.SetAlbumTitle(&HSTRING::from(album)).map_err(|e| e.to_string())?;
    updater.Update().map_err(|e| e.to_string())?;
    let state = match status {
        "playing" => MediaPlaybackStatus::Playing,
        "stopped" => MediaPlaybackStatus::Stopped,
        _ => MediaPlaybackStatus::Paused,
    };
    sm.SetPlaybackStatus(state).map_err(|e| e.to_string())?;
    let span = |ms: i64| windows::Foundation::TimeSpan { Duration: ms.max(0) * 10_000 };
    let timeline = SystemMediaTransportControlsTimelineProperties::new().map_err(|e| e.to_string())?;
    timeline.SetStartTime(span(0)).map_err(|e| e.to_string())?;
    timeline.SetMinSeekTime(span(0)).map_err(|e| e.to_string())?;
    timeline.SetPosition(span(position_ms)).map_err(|e| e.to_string())?;
    timeline.SetEndTime(span(duration_ms)).map_err(|e| e.to_string())?;
    timeline.SetMaxSeekTime(span(duration_ms)).map_err(|e| e.to_string())?;
    sm.UpdateTimelineProperties(&timeline).map_err(|e| e.to_string())?;
    Ok(())
}

/// The buttons the system sent since the last call (`play`, `pause`, ...).
pub fn take_buttons() -> Vec<String> {
    match BUTTONS.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(_) => Vec::new(),
    }
}
