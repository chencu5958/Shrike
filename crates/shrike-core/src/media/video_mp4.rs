//! Full-color MP4 playback through Windows Media Foundation's Source Reader.
//!
//! `Video::open_mp4` decodes the file's video track on a background thread
//! (RGB32 output, scaled down to 480 wide by Media Foundation) and keeps a
//! small queue of decoded RGBA frames. The phone display pulls the frame for
//! its playback clock; seeking and looping go through `SetCurrentPosition`.
//! The audio track is decoded directly from the same `.mp4` by rodio
//! (symphonia's isomp4 + aac).

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, Once};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MFMediaType_Video, MFStartup,
    MFVideoFormat_NV12, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_STREAMTICK,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
    MFCreateMediaType, MFCreateSourceReaderFromURL,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

/// Frames kept decoded ahead of the playback clock.
const QUEUE_CAP: usize = 8;
/// Downscaled width of the decoded frames (keeps the phone upload small).
const TARGET_WIDTH: u32 = 480;

pub struct Frame {
    pub time: f64,
    pub serial: u64,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct State {
    pub ready: bool,
    pub error: Option<String>,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    pub frames: VecDeque<Frame>,
    pub seek: Option<f64>,
    pub stop: bool,
    pub serial: u64,
}

pub struct Shared {
    pub state: Mutex<State>,
    pub cv: Condvar,
}

impl Shared {
    fn new() -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State::default()),
            cv: Condvar::new(),
        })
    }
}

pub struct Mp4Handle {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Mp4Handle {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.stop = true;
        }
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Mp4Handle {
    /// Open `path` and wait until the decoder thread reported the video's size,
    /// duration and frame rate.
    pub fn open(path: &str) -> Result<Mp4Handle, String> {
        static MF_ONCE: Once = Once::new();
        MF_ONCE.call_once(|| unsafe {
            let _ = MFStartup(MF_VERSION, 0);
        });
        let shared = Shared::new();
        let thread_shared = shared.clone();
        let url = file_url(path);
        let thread = std::thread::Builder::new()
            .name("shrike-mp4".to_string())
            .spawn(move || {
                let result = unsafe { decode_loop(&url, &thread_shared) };
                if let Err(e) = result {
                    let mut st = thread_shared
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if !st.ready {
                        st.error = Some(e);
                    } else if st.frames.is_empty() {
                        st.error = Some(e);
                    }
                    st.ready = true;
                    drop(st);
                    thread_shared.cv.notify_all();
                }
            })
            .map_err(|e| format!("spawn mp4 decoder: {e}"))?;

        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while !st.ready {
            let (guard, timeout) = shared
                .cv
                .wait_timeout(st, Duration::from_secs(5))
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
            if timeout.timed_out() && !st.ready {
                st.error = Some("timed out opening the video".to_string());
                break;
            }
        }
        if let Some(err) = st.error.take() {
            return Err(err);
        }
        drop(st);
        Ok(Mp4Handle {
            shared,
            thread: Some(thread),
        })
    }

    pub fn width(&self) -> u32 {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).width
    }

    pub fn height(&self) -> u32 {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).height
    }

    pub fn fps(&self) -> f64 {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).fps
    }

    pub fn duration(&self) -> f64 {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .duration
    }

    /// Ask the decoder thread to jump to `target` seconds and drop its queue.
    pub fn request_seek(&self, target: f64) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.seek = Some(target.max(0.0));
        st.frames.clear();
        drop(st);
        self.shared.cv.notify_all();
    }

    /// Copy the decoded frame for `target` seconds into `scratch`. Returns
    /// `true` when a new frame was copied (so the caller uploads it).
    pub fn adopt(&self, target: f64, scratch: &mut Vec<u8>, last_serial: &mut u64) -> bool {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let duration = st.duration;
        // Decoder far from the playhead (lagging behind, or the clock jumped):
        // ask it to jump instead of draining frames one by one. The gaps are
        // generous: a seek throws the queue away and re-decodes a whole GOP,
        // which looks like the video being held and, near the loop point,
        // like it restarting from the beginning. Only a stall of whole
        // seconds justifies that.
        if let (Some(front), Some(back)) = (st.frames.front(), st.frames.back()) {
            if ahead_of(front.time, target, duration) > 2.0
                || ahead_of(back.time, target, duration) < -2.5
            {
                st.seek = Some(target.max(0.0));
                st.frames.clear();
                drop(st);
                self.shared.cv.notify_all();
                return false;
            }
        }
        // Newest frame that is not more than 40 ms ahead of the playhead.
        let mut pick: Option<(usize, u64)> = None;
        for i in (0..st.frames.len()).rev() {
            let f = &st.frames[i];
            if ahead_of(f.time, target, duration) <= 0.04 {
                pick = Some((i, f.serial));
                break;
            }
        }
        if pick.is_none() {
            // After a seek the first decoded frame can be a little past the
            // target (it starts at the nearest keyframe): accept a close one.
            if let Some(front) = st.frames.front() {
                if ahead_of(front.time, target, duration) <= 0.5 {
                    pick = Some((0, front.serial));
                } else {
                    st.seek = Some(target.max(0.0));
                    st.frames.clear();
                    drop(st);
                    self.shared.cv.notify_all();
                    return false;
                }
            }
        }
        let Some((idx, serial)) = pick else {
            return false;
        };
        if serial == *last_serial && !scratch.is_empty() {
            return false;
        }
        scratch.clear();
        scratch.extend_from_slice(&st.frames[idx].rgba);
        *last_serial = serial;
        // Drop the frames older than the one we picked (keep the queue short).
        for _ in 0..idx {
            st.frames.pop_front();
        }
        drop(st);
        self.shared.cv.notify_all();
        true
    }
}

/// Signed distance from the playhead (`target`) to `time` on the looping
/// timeline: negative is behind, positive is ahead, wrapped into
/// (-duration/2, duration/2] so a queue that crossed the loop point still
/// compares correctly.
fn ahead_of(time: f64, target: f64, duration: f64) -> f64 {
    if duration <= 0.0 {
        return time - target;
    }
    let d = (time - target).rem_euclid(duration);
    if d > duration / 2.0 {
        d - duration
    } else {
        d
    }
}


fn file_url(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    if normalized.starts_with("file://") {
        normalized
    } else if normalized.starts_with('/') {
        format!("file://{normalized}")
    } else {
        format!("file:///{normalized}")
    }
}

fn prop_i64(value: i64) -> PROPVARIANT {
    let mut p = PROPVARIANT::default();
    // PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop<PROPVARIANT_0_0> } }
    // is repr(C) and transparent around PROPVARIANT_0_0 at offset 0.
    unsafe {
        let raw = &mut p as *mut PROPVARIANT as *mut WindowsPropVariant;
        (*raw).vt = VT_I8;
        (*raw).Anonymous.hVal = value;
    }
    p
}

#[repr(C)]
#[allow(non_snake_case)]
struct WindowsPropVariant {
    vt: windows::Win32::System::Variant::VARENUM,
    wReserved1: u16,
    wReserved2: u16,
    wReserved3: u16,
    Anonymous: WindowsPropVariantValue,
}

#[repr(C)]
#[allow(non_snake_case)]
union WindowsPropVariantValue {
    hVal: i64,
    uhVal: u64,
    _pad: [u8; 16],
}

unsafe fn decode_loop(url: &str, shared: &Arc<Shared>) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let wide = HSTRING::from(url);
    let reader: IMFSourceReader = unsafe {
        MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None::<&IMFAttributes>)
    }
    .map_err(|e| format!("MFCreateSourceReaderFromURL: {e}"))?;

    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let native: IMFMediaType = unsafe { reader.GetNativeMediaType(stream, 0) }
        .map_err(|e| format!("no video stream: {e}"))?;
    let native_attrs: IMFAttributes = native
        .cast()
        .map_err(|e| format!("native media type attributes: {e}"))?;
    let native_size = unsafe { native_attrs.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
    let rate = unsafe { native_attrs.GetUINT64(&MF_MT_FRAME_RATE) }.unwrap_or((30u64 << 32) | 1);
    let num = (rate >> 32) as u32;
    let den = (rate & 0xffff_ffff) as u32;
    let fps = if den > 0 && num > 0 {
        num as f64 / den as f64
    } else {
        30.0
    };

    let duration = unsafe {
        reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    }
    .ok()
    .map(|p| unsafe {
        let raw = &p as *const PROPVARIANT as *const WindowsPropVariant;
        (*raw).Anonymous.uhVal as f64 / 1e7
    })
    .filter(|d| *d > 0.0)
    .unwrap_or(0.0);

    // Ask the H.264 decoder for its native NV12 output (uncompressed YUV 4:2:0)
    // and convert to RGBA ourselves at the phone's target size. RGB32 output
    // depends on a video processor MFT that may not be installed.
    let mt: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(|e| e.to_string())?;
    let mt_attrs: IMFAttributes = mt.cast().map_err(|e| e.to_string())?;
    unsafe {
        mt_attrs
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| e.to_string())?;
        mt_attrs
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
            .map_err(|e| e.to_string())?;
    }
    unsafe { reader.SetCurrentMediaType(stream, None, &mt) }
        .map_err(|e| format!("the video decoder refused NV12 output: {e}"))?;

    let current: IMFMediaType = unsafe { reader.GetCurrentMediaType(stream) }
        .map_err(|e| format!("current media type: {e}"))?;
    let cur_attrs: IMFAttributes = current
        .cast()
        .map_err(|e| format!("current media type attributes: {e}"))?;
    let size = unsafe { cur_attrs.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(native_size);
    let src_w = ((size >> 32) as u32).max(2);
    let src_h = ((size & 0xffff_ffff) as u32).max(2);
    let y_stride = unsafe { cur_attrs.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|s| s as i32)
        .unwrap_or(src_w as i32);
    let y_stride_abs = y_stride.unsigned_abs() as usize;

    // Output size: downscale to TARGET_WIDTH keeping the aspect (even rows).
    let (out_w, out_h) = if src_w > TARGET_WIDTH {
        let tw = TARGET_WIDTH;
        let th = ((src_h as u64 * tw as u64 + src_w as u64 / 2) / src_w as u64) as u32 & !1;
        (tw, th.max(2))
    } else {
        (src_w & !1, src_h & !1)
    };

    {
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.width = out_w;
        st.height = out_h;
        st.fps = fps;
        st.duration = duration;
        st.ready = true;
    }
    shared.cv.notify_all();

    let null_guid = GUID::from_u128(0);
    let mut end_of_stream = false;
    // After a seek the reader starts at the keyframe before the target: the
    // frames before `skip_to` are decoded (to reach the target) but not kept.
    let mut skip_to: Option<f64> = None;
    loop {
        {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.stop {
                return Ok(());
            }
            if let Some(target) = st.seek.take() {
                drop(st);
                let p = prop_i64((target.max(0.0) * 1e7) as i64);
                // A failed seek must not kill the decoder thread (that would
                // hold the picture forever with nothing saying why): put the
                // request back and retry on the next pass.
                if unsafe { reader.SetCurrentPosition(&null_guid, &p) }.is_err() {
                    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.seek = Some(target);
                    drop(st);
                    let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = shared
                        .cv
                        .wait_timeout(guard, Duration::from_millis(8))
                        .unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.frames.clear();
                end_of_stream = false;
                skip_to = Some(target.max(0.0));
                continue;
            }
            if st.frames.len() >= QUEUE_CAP {
                let _ = shared
                    .cv
                    .wait_timeout(st, Duration::from_millis(8))
                    .unwrap_or_else(|e| e.into_inner());
                continue;
            }
        }

        let mut flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample: Option<IMFSample> = None;
        unsafe {
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )
        }
        .map_err(|e| format!("ReadSample: {e}"))?;

        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            // Loop: go back to the start once the queue has drained.
            end_of_stream = true;
            skip_to = None;
            let p = prop_i64(0);
            // Same: a failed loop seek is retried, not fatal.
            if unsafe { reader.SetCurrentPosition(&null_guid, &p) }.is_err() {
                let guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let _ = shared
                    .cv
                    .wait_timeout(guard, Duration::from_millis(8))
                    .unwrap_or_else(|e| e.into_inner());
            }
            continue;
        }
        if flags & MF_SOURCE_READERF_STREAMTICK.0 as u32 != 0 || sample.is_none() {
            continue;
        }
        let _ = end_of_stream;
        let time = timestamp as f64 / 1e7;
        if let Some(t) = skip_to {
            if time < t - 0.05 {
                continue;
            }
            skip_to = None;
        }
        let sample = sample.unwrap();
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }
            .map_err(|e| format!("sample buffer: {e}"))?;
        let mut ptr = std::ptr::null_mut::<u8>();
        let mut len = 0u32;
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut len)) }
            .map_err(|e| format!("lock sample: {e}"))?;
        let y_plane = y_stride_abs * src_h as usize;
        let uv_plane = y_stride_abs * (src_h as usize / 2);
        if ptr.is_null() || (len as usize) < y_plane + uv_plane {
            let _ = unsafe { buffer.Unlock() };
            continue;
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        let y_buf = &bytes[..y_plane];
        let uv_buf = &bytes[y_plane..y_plane + uv_plane];
        let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];
        // NV12: full-size Y plane, half-size interleaved U,V plane. BT.601
        // limited range; nearest sampling down to the output size.
        for oy in 0..out_h as usize {
            let sy = ((oy as u64 * 2 + 1) * src_h as u64 / (out_h as u64 * 2)) as usize;
            let sy = sy.min(src_h as usize - 1);
            let y_row = sy * y_stride_abs;
            let uv_row = (sy / 2) * y_stride_abs;
            let dst_row = oy * out_w as usize * 4;
            for ox in 0..out_w as usize {
                let sx = ((ox as u64 * 2 + 1) * src_w as u64 / (out_w as u64 * 2)) as usize;
                let sx = sx.min(src_w as usize - 1);
                let yv = y_buf[y_row + sx] as i32 - 16;
                let uv_at = uv_row + (sx & !1);
                let u = uv_buf[uv_at] as i32 - 128;
                let v = uv_buf[uv_at + 1] as i32 - 128;
                let r = (298 * yv + 409 * v + 128) >> 8;
                let g = (298 * yv - 100 * u - 208 * v + 128) >> 8;
                let b = (298 * yv + 516 * u + 128) >> 8;
                let d = dst_row + ox * 4;
                rgba[d] = r.clamp(0, 255) as u8;
                rgba[d + 1] = g.clamp(0, 255) as u8;
                rgba[d + 2] = b.clamp(0, 255) as u8;
                rgba[d + 3] = 255;
            }
        }
        let _ = unsafe { buffer.Unlock() };

        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.serial += 1;
        let serial = st.serial;
        st.frames.push_back(Frame {
            time,
            serial,
            rgba,
        });
        while st.frames.len() > QUEUE_CAP {
            st.frames.pop_front();
        }
        drop(st);
        shared.cv.notify_all();
    }
}
