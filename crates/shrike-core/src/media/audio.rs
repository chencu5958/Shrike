//! Audio playback for extensions (`shrike.phone.audio`) and SRK modules
//! (`shrike.srk` sound): one mp3/wav/mp4 file at a time **per owner** (the
//! extension or module that opened it), all mixed into the one default output
//! device (rodio).
//!
//! [`Mixer`] owns the output stream (opened on first use) and hands each
//! [`Audio`] track its own rodio `Player` on that stream. Every track has its
//! own thread, so opening a file (and the blocking decoder) never runs on the
//! game's tick thread, and one owner's music never stops another's. The
//! engine side only sends commands and reads the shared state.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Samples kept for the visualizer (mono, at the file's rate).
const RING_CAP: usize = 4096;
/// FFT size: ~21 ms at 48 kHz, 1024 bins is plenty for 16-32 bands.
const FFT_N: usize = 1024;

/// A ring of the most recent mono samples, written by the playback thread and
/// read by the visualizer.
struct Ring {
    samples: Vec<f32>,
    pos: usize,
    rate: f32,
}

impl Ring {
    fn new() -> Self {
        Self {
            samples: vec![0.0; RING_CAP],
            pos: 0,
            rate: 0.0,
        }
    }

    fn reset(&mut self, rate: f32) {
        self.samples.fill(0.0);
        self.pos = 0;
        self.rate = rate;
    }

    fn clear(&mut self) {
        self.samples.fill(0.0);
        self.pos = 0;
    }

    fn push(&mut self, sample: f32) {
        self.samples[self.pos] = sample;
        self.pos = (self.pos + 1) % RING_CAP;
    }

    /// The last `n` samples, oldest first (padded with zeros at the front
    /// until enough samples arrived).
    fn last(&self, n: usize) -> Vec<f32> {
        let n = n.min(RING_CAP);
        let mut out = Vec::with_capacity(n);
        let start = (self.pos + RING_CAP - n) % RING_CAP;
        for i in 0..n {
            out.push(self.samples[(start + i) % RING_CAP]);
        }
        out
    }
}

/// Wraps a source and copies its mono mix into a [`Ring`] for the visualizer.
struct Tap<S> {
    inner: S,
    ring: Arc<Mutex<Ring>>,
    channels: usize,
    next_ch: usize,
    sum: f32,
}

impl<S: rodio::Source> Tap<S> {
    fn new(inner: S, ring: Arc<Mutex<Ring>>) -> Self {
        let channels = inner.channels().get().max(1) as usize;
        Self {
            inner,
            ring,
            channels,
            next_ch: 0,
            sum: 0.0,
        }
    }
}

impl<S: rodio::Source> Iterator for Tap<S> {
    type Item = S::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let s = self.inner.next()?;
        self.sum += s as f32;
        self.next_ch += 1;
        if self.next_ch >= self.channels {
            let mono = self.sum / self.channels as f32;
            self.sum = 0.0;
            self.next_ch = 0;
            if let Ok(mut r) = self.ring.lock() {
                r.push(mono);
            }
        }
        Some(s)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<S: rodio::Source> rodio::Source for Tap<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

/// In-place radix-2 FFT (`re.len()` must be a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let ur = re[i + k];
                let ui = im[i + k];
                let vr = re[i + k + len / 2] * cr - im[i + k + len / 2] * ci;
                let vi = re[i + k + len / 2] * ci + im[i + k + len / 2] * cr;
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + len / 2] = ur - vr;
                im[i + k + len / 2] = ui - vi;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// `count` log-spaced bands from 40 Hz to 12 kHz (or Nyquist), each 0..1.
fn spectrum(ring: &Ring, count: usize) -> Vec<f32> {
    let count = count.clamp(1, 64);
    let rate = ring.rate;
    if rate <= 0.0 {
        return vec![0.0; count];
    }
    let mut samples = ring.last(FFT_N);
    if samples.iter().all(|s| *s == 0.0) {
        return vec![0.0; count];
    }
    samples.resize(FFT_N, 0.0);
    let mut re = vec![0.0f32; FFT_N];
    let mut im = vec![0.0f32; FFT_N];
    for i in 0..FFT_N {
        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT_N as f32 - 1.0)).cos();
        re[i] = samples[i] * w;
    }
    fft(&mut re, &mut im);
    let lo = 40.0f32;
    let hi = (rate * 0.5).min(12000.0).max(lo * 2.0);
    let mut out = vec![0.0f32; count];
    for (b, slot) in out.iter_mut().enumerate() {
        let f0 = lo * (hi / lo).powf(b as f32 / count as f32);
        let f1 = lo * (hi / lo).powf((b + 1) as f32 / count as f32);
        let k0 = (((f0 / rate) * FFT_N as f32).floor() as usize).clamp(1, FFT_N / 2 - 1);
        let k1 = ((((f1 / rate) * FFT_N as f32).ceil() as usize).min(FFT_N / 2)).max(k0 + 1);
        let mut mag = 0.0f32;
        for k in k0..k1 {
            let m = (re[k] * re[k] + im[k] * im[k]).sqrt() / FFT_N as f32;
            if m > mag {
                mag = m;
            }
        }
        // A full-scale sine through a Hann window peaks near 0.25.
        *slot = (mag * 4.0).clamp(0.0, 1.0).sqrt();
    }
    out
}

/// What the extension sees: the open file, whether it plays, and where it is.
#[derive(Default)]
pub struct AudioState {
    pub id: String,
    pub duration: f64,
    pub playing: bool,
    /// Seconds the clock was at when it was last (re)started or paused.
    base: f64,
    /// When `base` was set (only meaningful while playing).
    at: Option<Instant>,
}

impl AudioState {
    /// Seconds into the file now.
    pub fn position(&self) -> f64 {
        if self.playing {
            if let Some(at) = self.at {
                return (self.base + at.elapsed().as_secs_f64()).min(self.duration.max(0.0));
            }
        }
        self.base
    }

    /// True once a playing file has run to its end.
    pub fn finished(&self) -> bool {
        self.playing && self.duration > 0.0 && self.position() >= self.duration
    }
}

enum Cmd {
    Open {
        id: String,
        path: std::path::PathBuf,
        reply: Sender<Option<f64>>,
    },
    Play,
    Pause,
    Toggle,
    Seek(f64),
    Stop,
    Close,
    /// Silence this track without stopping it: the file keeps decoding, so
    /// its clock and spectrum stay live (the dev page plays the sound itself
    /// while the game keeps the state).
    Mute(bool),
}

/// The one output device of the process: every [`Audio`] track mixes into it.
/// Opened lazily on the first `connect` (so a session that never plays
/// anything never opens the device).
pub struct Mixer {
    sink: Mutex<Option<rodio::stream::MixerDeviceSink>>,
}

impl Mixer {
    pub fn new() -> Arc<Mixer> {
        Arc::new(Mixer {
            sink: Mutex::new(None),
        })
    }

    /// A new player mixed into the shared output device. `None` when there is
    /// no output device.
    pub fn connect(&self) -> Option<rodio::Player> {
        let mut sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        if sink.is_none() {
            match rodio::stream::DeviceSinkBuilder::open_default_sink() {
                Ok(s) => *sink = Some(s),
                Err(_) => return None,
            }
        }
        let s = sink.as_ref()?;
        Some(rodio::Player::connect_new(s.mixer()))
    }

    /// True once an output device is open.
    pub fn is_open(&self) -> bool {
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer {
            sink: Mutex::new(None),
        }
    }
}

/// One owner's audio track (an extension, or an SRK module).
pub struct Audio {
    tx: Sender<Cmd>,
    state: Arc<Mutex<AudioState>>,
    /// Recent samples for the spectrum visualizer.
    ring: Arc<Mutex<Ring>>,
    /// The output device shared with the other tracks.
    mixer: Arc<Mixer>,
    /// The file last opened (for the dev page's browser audio takeover).
    path: Mutex<Option<std::path::PathBuf>>,
}

impl Audio {
    pub fn new(mixer: Arc<Mixer>) -> Audio {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(AudioState::default()));
        let ring = Arc::new(Mutex::new(Ring::new()));
        let thread_state = state.clone();
        let thread_ring = ring.clone();
        let thread_mixer = mixer.clone();
        let _ = std::thread::Builder::new()
            .name("shrike-audio".to_string())
            .spawn(move || run(rx, thread_state, thread_ring, thread_mixer));
        Audio {
            tx,
            state,
            ring,
            mixer,
            path: Mutex::new(None),
        }
    }

    /// `count` spectrum bands (0..1) of the open file, for visualizers.
    pub fn bands(&self, count: usize) -> Vec<f32> {
        let r = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        spectrum(&r, count)
    }

    /// Open `path` under `id` and start playing. Returns the length in seconds
    /// (None when the file cannot be decoded or there is no output device).
    pub fn open(&self, id: &str, path: &std::path::Path) -> Option<f64> {
        *self.path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_path_buf());
        let (reply, rx) = channel();
        self.tx
            .send(Cmd::Open {
                id: id.to_string(),
                path: path.to_path_buf(),
                reply,
            })
            .ok()?;
        rx.recv_timeout(std::time::Duration::from_secs(3)).ok().flatten()
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn resume(&self) {
        let _ = self.tx.send(Cmd::Play);
    }

    pub fn toggle(&self) {
        let _ = self.tx.send(Cmd::Toggle);
    }

    pub fn seek(&self, secs: f64) {
        let _ = self.tx.send(Cmd::Seek(secs));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn close(&self) {
        *self.path.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let _ = self.tx.send(Cmd::Close);
    }

    /// Silence (`true`) or restore this track's output. Decoding, the clock
    /// and the spectrum keep running while muted.
    pub fn set_muted(&self, muted: bool) {
        let _ = self.tx.send(Cmd::Mute(muted));
    }

    /// The file this track last opened.
    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.path.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The output device this track mixes into.
    pub fn mixer(&self) -> Arc<Mixer> {
        self.mixer.clone()
    }

    /// (playing, position seconds, duration seconds) of the open file.
    pub fn state(&self) -> (bool, f64, f64) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.finished() {
            st.playing = false;
            st.base = st.duration;
            st.at = None;
        }
        (st.playing, st.position(), st.duration)
    }

    /// The id of the open file (empty: none).
    pub fn id(&self) -> String {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .id
            .clone()
    }
}

impl Default for Audio {
    fn default() -> Self {
        Self::new(Mixer::new())
    }
}

fn run(
    rx: Receiver<Cmd>,
    state: Arc<Mutex<AudioState>>,
    ring: Arc<Mutex<Ring>>,
    mixer: Arc<Mixer>,
) {
    use rodio::{Decoder, Player, Source};

    let mut sink: Option<Player> = None;
    let mut muted = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Open { id, path, reply } => {
                if sink.is_none() {
                    sink = mixer.connect();
                }
                let Some(k) = sink.as_ref() else {
                    let _ = reply.send(None);
                    continue;
                };
                k.stop();
                k.set_volume(if muted { 0.0 } else { 1.0 });
                let decoded = std::fs::File::open(&path)
                    .ok()
                    .and_then(|f| Decoder::try_from(f).ok());
                match decoded {
                    Some(src) => {
                        let duration = src.total_duration().map(|d| d.as_secs_f64()).unwrap_or(0.0);
                        let rate = src.sample_rate().get() as f32;
                        ring.lock().unwrap_or_else(|e| e.into_inner()).reset(rate);
                        k.append(Tap::new(src, ring.clone()));
                        k.play();
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        st.id = id;
                        st.duration = duration;
                        st.playing = true;
                        st.base = 0.0;
                        st.at = Some(Instant::now());
                        let _ = reply.send(Some(duration));
                    }
                    None => {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        st.id.clear();
                        st.playing = false;
                        let _ = reply.send(None);
                    }
                }
            }
            Cmd::Pause => {
                if let Some(k) = sink.as_ref() {
                    k.pause();
                }
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                if st.playing {
                    st.base = st.position();
                    st.playing = false;
                    st.at = None;
                }
            }
            Cmd::Play => {
                if let Some(k) = sink.as_ref() {
                    k.play();
                }
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                if !st.playing && !st.id.is_empty() {
                    if st.duration > 0.0 && st.base >= st.duration {
                        st.base = 0.0;
                    }
                    st.at = Some(Instant::now());
                    st.playing = true;
                }
            }
            Cmd::Toggle => {
                let playing = state.lock().unwrap_or_else(|e| e.into_inner()).playing;
                if playing {
                    if let Some(k) = sink.as_ref() {
                        k.pause();
                    }
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.playing {
                        st.base = st.position();
                        st.playing = false;
                        st.at = None;
                    }
                } else {
                    if let Some(k) = sink.as_ref() {
                        k.play();
                    }
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    if !st.id.is_empty() {
                        if st.duration > 0.0 && st.base >= st.duration {
                            st.base = 0.0;
                        }
                        st.at = Some(Instant::now());
                        st.playing = true;
                    }
                }
            }
            Cmd::Seek(secs) => {
                if let Some(k) = sink.as_ref() {
                    let _ = k.try_seek(std::time::Duration::from_secs_f64(secs.max(0.0)));
                }
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.base = secs.max(0.0);
                if st.playing {
                    st.at = Some(Instant::now());
                }
            }
            Cmd::Stop => {
                if let Some(k) = sink.as_ref() {
                    k.stop();
                }
                ring.lock().unwrap_or_else(|e| e.into_inner()).clear();
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.playing = false;
                st.base = 0.0;
                st.at = None;
            }
            Cmd::Close => {
                if let Some(k) = sink.as_ref() {
                    k.stop();
                }
                ring.lock().unwrap_or_else(|e| e.into_inner()).clear();
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.id.clear();
                st.duration = 0.0;
                st.playing = false;
                st.base = 0.0;
                st.at = None;
            }
            Cmd::Mute(on) => {
                muted = on;
                if let Some(k) = sink.as_ref() {
                    k.set_volume(if on { 0.0 } else { 1.0 });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_clock_advances_while_playing_and_freezes_when_paused() {
        let mut st = AudioState::default();
        st.id = "x".into();
        st.duration = 100.0;
        st.playing = true;
        st.base = 5.0;
        st.at = Some(Instant::now());
        assert!(st.position() >= 5.0);
        // Paused: the position stays put.
        st.base = st.position();
        st.playing = false;
        st.at = None;
        let frozen = st.position();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(st.position(), frozen);
    }

    #[test]
    fn a_playing_file_that_reached_its_end_is_finished() {
        let mut st = AudioState::default();
        st.duration = 10.0;
        st.playing = true;
        st.base = 9.99;
        st.at = Some(Instant::now() - std::time::Duration::from_millis(50));
        assert!(st.finished());
        st.playing = false;
        assert!(!st.finished());
    }

    #[test]
    fn decodes_the_mp4_audio_track_directly() {
        let p = shrike_common::assets::path(shrike_common::assets::media::TESTCARD_FILE);
        assert!(p.is_file(), "missing {}", p.display());
        let f = std::fs::File::open(&p).unwrap();
        let d = rodio::Decoder::try_from(f);
        assert!(d.is_ok(), "mp4 audio: {:?}", d.err());
        let d = d.unwrap();
        use rodio::Source;
        assert!(d.sample_rate().get() > 0);
        assert!(d.channels().get() > 0);
    }

    #[test]
    fn the_spectrum_peaks_at_the_played_tone() {
        let mut ring = Ring::new();
        ring.reset(48000.0);
        let mut phase = 0.0f32;
        for _ in 0..RING_CAP {
            ring.push((2.0 * std::f32::consts::PI * 1000.0 * phase / 48000.0).sin());
            phase += 1.0;
        }
        let bands = spectrum(&ring, 16);
        assert_eq!(bands.len(), 16);
        let (peak, &max) = bands.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap();
        assert!(max > 0.5, "a full-scale 1 kHz tone is strong: {bands:?}");
        // 40 Hz..12 kHz log bands: 1 kHz is around band 8 of 16.
        assert!((6..=10).contains(&peak), "peak band {peak}: {bands:?}");
        assert!(bands[0] < 0.2, "no low-frequency energy: {bands:?}");
    }

    #[test]
    fn opening_a_missing_file_returns_none_and_leaves_no_id() {
        let audio = Audio::new(Mixer::new());
        assert_eq!(audio.open("x", std::path::Path::new("no-such-file.mp3")), None);
        assert_eq!(audio.id(), "");
    }

    #[test]
    fn every_owner_has_its_own_track_on_the_shared_mixer() {
        let phone = crate::phone::PhoneShared::new();
        let a = phone.audio_for("phone-music");
        let b = phone.audio_for("shrike-911");
        assert!(!Arc::ptr_eq(&a, &b), "two owners, two tracks");
        assert!(
            Arc::ptr_eq(&a, &phone.audio_for("phone-music")),
            "the same owner keeps its track"
        );
        assert!(phone.track("phone-music").is_some());
        assert!(phone.track("nobody").is_none());
        assert!(phone.open_tracks().is_empty(), "nothing is open yet");
        assert!(!phone.mixer.is_open(), "no output device before anything plays");
        // A missing file leaves the track without an id (so it is not an open
        // track), but the track remembers what it tried to open.
        let missing = std::path::Path::new("no-such-file.mp3");
        assert_eq!(a.open("song", missing), None);
        assert_eq!(a.id(), "");
        assert_eq!(a.path().as_deref(), Some(missing));
        assert!(phone.open_tracks().is_empty());
        a.close();
        assert_eq!(a.path(), None);
        // Muting every track touches both without opening the device.
        phone.set_audio_muted(true);
        phone.set_audio_muted(false);
    }
}
