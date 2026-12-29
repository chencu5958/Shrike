//! Phone display video: 1-bit frame files (`BAF1`) drawn on the phone glass.
//!
//! `shrike.phone.video(id, "badapple/frames.bin")` opens a frame file from the
//! extension's `assets/` folder and returns a handle. `shrike.ui.videoFrame(id,
//! x, y, w, h)` draws the frame for the current time (the frame is expanded
//! and uploaded to the display's image list only when it changes); the
//! handle's `play` / `pause` / `toggle` / `seek` / `close` control playback.
//!
//! File layout (little endian):
//!
//! ```text
//! "BAF1"              magic
//! u32 width, height   dots per frame
//! u32 count, fps
//! u32 offsets[count + 1]   byte offsets into the RLE data section
//! RLE data: per frame, runs of (u8 count, u8 value) over the packed 1-bit
//!           rows (row-major, LSB first)
//! ```

use std::time::Instant;

#[cfg(windows)]
use crate::media::video_mp4::Mp4Handle;

pub const MAGIC: &[u8; 4] = b"BAF1";

/// One opened video and its playback state.
pub struct Video {
    pub id: String,
    /// Dots per row / row count of a frame.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub count: u32,
    data: Vec<u8>,
    offsets: Vec<u32>,
    /// Fractional frame the clock started at, and when it (re)started.
    base_frame: f64,
    base: Instant,
    playing: bool,
    /// Frame index of the last upload (the image is rebuilt only when it
    /// changes).
    uploaded: Option<u32>,
    /// Reused buffer for the RGBA expansion of one frame.
    scratch: Vec<u8>,
    /// Full-color MP4 backend (Media Foundation). None for BAF1 files.
    #[cfg(windows)]
    mp4: Option<Mp4Handle>,
    /// Last decoded MP4 frame serial copied into `scratch`.
    #[cfg(windows)]
    mp4_serial: u64,
    /// Last playback target (seconds, wrapped) given to the MP4 decoder.
    #[cfg(windows)]
    mp4_target: f64,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

impl Video {
    /// Parse a `BAF1` frame file. Playback starts immediately, looping.
    pub fn open(id: &str, bytes: &[u8]) -> Result<Video, String> {
        if bytes.len() < 20 || &bytes[0..4] != MAGIC {
            return Err("not a BAF1 frame file".to_string());
        }
        let width = u32_at(bytes, 4);
        let height = u32_at(bytes, 8);
        let count = u32_at(bytes, 12);
        let fps = u32_at(bytes, 16) as f64;
        if width == 0 || height == 0 || count == 0 || fps <= 0.0 {
            return Err("empty frame file".to_string());
        }
        let table = 20 + (count as usize + 1) * 4;
        if bytes.len() < table {
            return Err("truncated frame index".to_string());
        }
        let mut offsets = Vec::with_capacity(count as usize + 1);
        for i in 0..=count as usize {
            offsets.push(u32_at(bytes, 20 + i * 4));
        }
        let data = bytes[table..].to_vec();
        Ok(Video {
            id: id.to_string(),
            width,
            height,
            fps,
            count,
            data,
            offsets,
            base_frame: 0.0,
            base: Instant::now(),
            playing: true,
            uploaded: None,
            scratch: Vec::new(),
            #[cfg(windows)]
            mp4: None,
            #[cfg(windows)]
            mp4_serial: 0,
            #[cfg(windows)]
            mp4_target: -1.0,
        })
    }

    /// Open a full-color MP4 file and decode its video track directly (Media
    /// Foundation on Windows; the audio track is decoded from the same file by
    /// rodio). Playback starts immediately, looping.
    pub fn open_mp4(id: &str, path: &str) -> Result<Video, String> {
        #[cfg(windows)]
        {
            let handle = Mp4Handle::open(path)?;
            let width = handle.width().max(1);
            let height = handle.height().max(1);
            let fps = if handle.fps() > 0.0 { handle.fps() } else { 30.0 };
            let duration = handle.duration();
            let count = ((duration * fps).round() as u32).max(1);
            Ok(Video {
                id: id.to_string(),
                width,
                height,
                fps,
                count,
                data: Vec::new(),
                offsets: Vec::new(),
                base_frame: 0.0,
                base: Instant::now(),
                playing: true,
                uploaded: None,
                scratch: Vec::new(),
                mp4: Some(handle),
                mp4_serial: 0,
                mp4_target: -1.0,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (id, path);
            Err("MP4 playback is only implemented on Windows".to_string())
        }
    }

    /// Seconds of video.
    pub fn duration(&self) -> f64 {
        self.count as f64 / self.fps
    }

    /// Seconds since the playback clock started (the video's own clock).
    pub fn time(&self) -> f64 {
        self.position() / self.fps
    }

    /// Fractional frame at the current time (not wrapped).
    fn position(&self) -> f64 {
        if self.playing {
            self.base_frame + self.base.elapsed().as_secs_f64() * self.fps
        } else {
            self.base_frame
        }
    }

    /// The frame index shown now (loops at the end).
    pub fn frame(&self) -> u32 {
        let n = self.count as f64;
        self.position().rem_euclid(n).floor() as u32
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_playing(&mut self, on: bool) {
        if on == self.playing {
            return;
        }
        if on {
            // Resume from where the pause froze the clock.
            self.base = Instant::now();
        } else {
            self.base_frame = self.position();
        }
        self.playing = on;
    }

    /// Jump to `frame` (fractional, wrapped) and keep the play state.
    pub fn seek(&mut self, frame: f64) {
        let n = self.count as f64;
        self.base_frame = frame.rem_euclid(n);
        self.base = Instant::now();
        self.uploaded = None;
        #[cfg(windows)]
        {
            self.mp4_target = -1.0;
            self.mp4_serial = 0;
        }
    }

    /// The frame index of the last upload (None: nothing uploaded yet).
    pub fn uploaded(&self) -> Option<u32> {
        self.uploaded
    }

    pub fn set_uploaded(&mut self, frame: u32) {
        self.uploaded = Some(frame);
    }

    /// Expand frame `frame` into RGBA. For BAF1: white where the bit is set,
    /// transparent elsewhere. For MP4: copy the decoded full-color frame for
    /// the current playback time. Returns `true` when `scratch` holds new
    /// pixels (the caller uploads them to the display image list).
    pub fn expand(&mut self, frame: u32) -> bool {
        #[cfg(windows)]
        if let Some(mp4) = &self.mp4 {
            let duration = self.duration();
            let raw = self.time();
            let target = if duration > 0.0 {
                raw.rem_euclid(duration)
            } else {
                raw
            };
            if (self.mp4_target < 0.0 && target > 0.5)
                || (self.mp4_target >= 0.0 && (target - self.mp4_target).abs() > 0.5)
            {
                mp4.request_seek(target);
            }
            self.mp4_target = target;
            return mp4.adopt(target, &mut self.scratch, &mut self.mp4_serial);
        }
        if self.uploaded == Some(frame) && !self.scratch.is_empty() {
            return false;
        }
        let n = (self.width * self.height) as usize;
        self.scratch.clear();
        self.scratch.resize(n * 4, 0);
        let a = self.offsets[frame as usize] as usize;
        let b = self.offsets[frame as usize + 1] as usize;
        let bytes = &self.data[a.min(self.data.len())..b.min(self.data.len())];
        let mut idx = 0usize;
        let mut i = 0usize;
        while i + 1 < bytes.len() && idx < n {
            let run = bytes[i] as usize;
            let value = bytes[i + 1];
            i += 2;
            if value == 0 {
                idx += run * 8;
                continue;
            }
            for _ in 0..run {
                for k in 0..8 {
                    if idx >= n {
                        break;
                    }
                    if value & (1 << k) != 0 {
                        let p = idx * 4;
                        self.scratch[p] = 255;
                        self.scratch[p + 1] = 255;
                        self.scratch[p + 2] = 255;
                        self.scratch[p + 3] = 255;
                    }
                    idx += 1;
                }
            }
        }
        true
    }

    /// The RGBA pixels of the last [`Video::expand`] call.
    pub fn pixels(&self) -> &[u8] {
        &self.scratch
    }
}

/// Image id a video's frame is uploaded under (never collides with the toast
/// icon, id 1).
pub fn image_id(id: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h | (1u64 << 63)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(width: u32, height: u32, fps: u32, frames: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        for v in [width, height, frames.len() as u32, fps] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let mut offsets = vec![0u32];
        for f in frames {
            offsets.push(offsets.last().unwrap() + f.len() as u32);
        }
        for o in &offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        for f in frames {
            out.extend_from_slice(f);
        }
        out
    }

    #[cfg(windows)]
    #[test]
    fn opens_the_mp4_directly_and_decodes_full_color_frames() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/shrike-common/assets/media/testcard.mp4");
        assert!(p.is_file(), "missing {}", p.display());
        let mut v = Video::open_mp4("testcard", &p.to_string_lossy()).unwrap();
        assert!(v.width >= 320 && v.height >= 200, "{}x{}", v.width, v.height);
        assert!(v.duration() > 100.0, "duration {}", v.duration());
        // Seek 30 s into the two-minute test card.
        v.seek(30.0 * v.fps);
        let start = std::time::Instant::now();
        let mut got = false;
        while start.elapsed() < std::time::Duration::from_secs(8) {
            if v.expand(v.frame()) {
                got = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(got, "decoder produced a frame");
        let px = v.pixels();
        assert_eq!(px.len(), (v.width * v.height * 4) as usize);
        assert!(px.chunks_exact(4).all(|c| c[3] == 255), "opaque RGBA");
        let lit = px
            .chunks_exact(4)
            .filter(|c| c[0] > 20 || c[1] > 20 || c[2] > 20)
            .count();
        assert!(lit > 1000, "frame has visible content: {lit} lit pixels");
        let colored = px
            .chunks_exact(4)
            .filter(|c| c[0].abs_diff(c[2]) > 15)
            .count();
        assert!(colored > 100, "full color, not grayscale: {colored} colored pixels");
    }

    #[cfg(windows)]
    #[test]
    fn mp4_playback_gives_a_new_frame_every_tick() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/shrike-common/assets/media/testcard.mp4");
        assert!(p.is_file(), "missing {}", p.display());
        let mut v = Video::open_mp4("testcard", &p.to_string_lossy()).unwrap();
        // The phone ticks at the game's frame rate (~15 Hz here); every tick
        // has to hand out the decoded frame for its playhead, not a stale one.
        let ticks = 24u32;
        let mut fresh = 0u32;
        for _ in 0..ticks {
            std::thread::sleep(std::time::Duration::from_millis(66));
            if v.expand(v.frame()) {
                fresh += 1;
            }
        }
        assert!(fresh + 3 >= ticks, "a new frame nearly every 66 ms tick: {fresh}/{ticks}");
    }

    #[test]
    fn opens_a_frame_file_and_expands_its_dots() {
        // 8 x 2 dots: frame 0 = first byte 0b0000_0001 (dot 0), frame 1 = 0xFF.
        let f0: &[u8] = &[2, 0b0000_0001, 1, 0xFF]; // run 2 of 0x01, run 1 of 0xFF
        let f1: &[u8] = &[2, 0xFF];
        let bytes = file(8, 2, 10, &[f0, f1]);
        let mut v = Video::open("t", &bytes).unwrap();
        assert_eq!((v.width, v.height, v.count, v.fps), (8, 2, 2, 10.0));
        assert!((v.duration() - 0.2).abs() < 1e-9);
        assert!(v.is_playing());
        assert_eq!(v.frame(), 0);
        v.expand(0);
        let px = v.pixels();
        assert_eq!(&px[0..4], &[255, 255, 255, 255], "dot 0 is lit");
        assert_eq!(&px[4..8], &[0, 0, 0, 0], "dot 1 is dark");
        assert_eq!(&px[8..12], &[0, 0, 0, 0], "dot 2 is dark");
        assert_eq!(&px[32..36], &[255, 255, 255, 255], "dot 8 (second byte) is lit");
        v.expand(1);
        let px = v.pixels();
        assert_eq!(px.len(), 8 * 2 * 4);
        assert!(px.chunks(4).all(|c| c == [255, 255, 255, 255]), "frame 1 is all lit");
    }

    #[test]
    fn pause_freezes_the_frame_and_resume_continues() {
        let f: &[u8] = &[2, 0xFF];
        let bytes = file(8, 2, 10, &[f, f]);
        let mut v = Video::open("t", &bytes).unwrap();
        v.set_playing(false);
        let at = v.frame();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(v.frame(), at, "paused: the frame does not move");
        v.set_playing(true);
        assert!(v.is_playing());
        // Seeking while paused jumps to that frame.
        v.set_playing(false);
        v.seek(1.0);
        assert_eq!(v.frame(), 1);
        v.set_playing(true);
        assert_eq!(v.frame(), 1, "resume continues from the seeked frame");
    }

    #[test]
    fn rejects_bad_files() {
        assert!(Video::open("t", b"").is_err());
        assert!(Video::open("t", b"nope").is_err());
        let mut bad = file(8, 2, 10, &[&[2, 0xFF]]);
        bad[4] = 0; // width 0
        assert!(Video::open("t", &bad).is_err());
    }

    #[test]
    fn the_image_id_never_collides_with_the_toast_icon() {
        let a = image_id("badapple");
        let b = image_id("other");
        assert!(a != b);
        assert!(a & (1 << 63) != 0, "high bit marks a video frame");
        assert!(a != 1);
    }
}
