//! The Windows SMTC side of the Tuner: the system media session (`Windows.Media.Control`,
//! GSMTC) — the same session the Windows media flyout shows for any player.
//!
//! Everything here blocks (`.join()` on the async WinRT calls), so the module
//! calls it from its `shrike-tuner` worker thread only, never from the script
//! thread. The worker owns one [`Smtc`]: the session manager is requested
//! once and cached, and the current session's cover is read only when the
//! track changes — not on every poll.

use std::ffi::c_void;
use windows::Foundation::TimeSpan;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    IGlobalSystemMediaTransportControlsSessionManagerStatics,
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

/// The worker-owned SMTC state: the session manager and the cover cache.
#[derive(Default)]
pub struct Smtc {
    manager: Option<Manager>,
    /// `(identity, path)` of the cover file already written for the current
    /// track, so the thumbnail is read from the session only when the track
    /// changes, not on every 250 ms poll.
    cover: Option<(String, String)>,
}

impl Smtc {
    pub fn new() -> Self {
        Self {
            manager: None,
            cover: None,
        }
    }

    /// The cached session manager, requested once on first use (`RequestAsync`
    /// is a heavyweight enumeration the system must walk; re-requesting it on
    /// every poll costs far more than reading the sessions does).
    fn manager(&mut self) -> Result<&Manager, String> {
        if self.manager.is_none() {
            self.manager = Some(create_manager()?);
        }
        Ok(self.manager.as_ref().expect("just created"))
    }

    /// The current session (what the Windows flyout shows) and every session
    /// the system has.
    pub fn snapshot(&mut self) -> Result<(Track, Vec<Track>), String> {
        // Clone (an AddRef) instead of holding the borrow: `read` needs
        // `&mut self` for the cover cache.
        let manager = self.manager()?.clone();
        let current = match manager.GetCurrentSession() {
            Ok(session) => self.read(&session, true),
            Err(_) => Track::default(),
        };
        let mut sessions = Vec::new();
        if let Ok(list) = manager.GetSessions() {
            for session in list {
                sessions.push(self.read(&session, false));
            }
        }
        Ok((current, sessions))
    }

    /// Carries out a transport command on the current session. `Ok(accepted)`
    /// tells whether the player took it.
    pub fn apply(&mut self, command: &Command) -> Result<bool, String> {
        let manager = self.manager()?;
        let session = manager.GetCurrentSession().map_err(|e| e.to_string())?;
        let op = match command {
            Command::Play => session.TryPlayAsync(),
            Command::Pause => session.TryPauseAsync(),
            Command::Toggle => session.TryTogglePlayPauseAsync(),
            Command::Next => session.TrySkipNextAsync(),
            Command::Previous => session.TrySkipPreviousAsync(),
            // The API takes the position in 100 ns ticks.
            Command::Seek(ms) => session.TryChangePlaybackPositionAsync(ms * 10_000),
            // Publish rides the worker channel, not the session manager.
            Command::Publish(_) => return Ok(true),
        }
        .map_err(|e| e.to_string())?;
        op.join().map_err(|e| e.to_string())
    }

    /// Reads one session: playback state, controls, timeline and the media
    /// properties (title / artist / album). With `with_cover` the thumbnail
    /// is read too (only the current session needs one) — unless the cover
    /// for this exact track is already cached.
    fn read(&mut self, session: &Session, with_cover: bool) -> Track {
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
                track.can_play = controls.IsPlayEnabled().unwrap_or(false);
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
                let key = format!(
                    "{}|{}|{}|{}",
                    track.source, track.title, track.artist, track.album
                );
                let cached = self
                    .cover
                    .as_ref()
                    .and_then(|(cached_key, path)| (cached_key == &key).then(|| path.clone()));
                track.cover = cached.unwrap_or_else(|| {
                    let path = cover(&props, &track).unwrap_or_default();
                    if !path.is_empty() {
                        self.cover = Some((key, path.clone()));
                    }
                    path
                });
            }
        }
        track
    }
}

/// Requests the session manager once: raw-dylib activation (see the comment
/// on [`Guid`]), then the typed vtable's `RequestAsync` member — no slot
/// arithmetic, so a `windows` crate upgrade cannot silently shift it.
fn create_manager() -> Result<Manager, String> {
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
    let statics =
        unsafe { IGlobalSystemMediaTransportControlsSessionManagerStatics::from_raw(factory) };
    let mut raw: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { (statics.vtable().RequestAsync)(statics.as_raw(), &mut raw) };
    if hr.is_err() || raw.is_null() {
        return Err(format!("RequestAsync failed (0x{:08X})", hr.0 as u32));
    }
    let op: windows_future::IAsyncOperation<Manager> = unsafe { Interface::from_raw(raw) };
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
    // Rewrite when the artwork changed for the same track (the hash only
    // names it); otherwise leave the file alone.
    let stale = match std::fs::read(&path) {
        Ok(existing) => existing != bytes,
        Err(_) => true,
    };
    if stale {
        std::fs::write(&path, &bytes).ok()?;
    }
    Some(path.to_string_lossy().to_string())
}

/// Removes cover files older than a day: they are never deleted otherwise,
/// so a long library would quietly fill the temp dir. Called once when the
/// worker's platform comes up.
pub fn clean_covers() {
    let dir = std::env::temp_dir().join("shrike-tuner");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("cover-") {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|m| now.duration_since(m).ok())
            .map(|d| d.as_secs() > 24 * 3600)
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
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
