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

use crate::media::radio_inject;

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

/// Target integrated loudness of the game's own radio stations (-14 LUFS, the
/// level its per-track audio headroom values converge on).
pub const TARGET_LUFS: f64 = -14.0;
/// Length of one BS.1770 loudness measurement block (400 ms).
const BLOCK_S: f64 = 0.4;
/// Absolute gate: silence below this never moves the loudness estimate.
const ABS_GATE_LUFS: f64 = -70.0;
/// Gain limits relative to `target_lufs` + `gain_db`.
const MIN_GAIN_DB: f64 = -12.0;
const MAX_GAIN_DB: f64 = 6.0;
/// Soft limiter knee: above this level the samples saturate smoothly to 1.0.
const LIMIT_KNEE: f32 = 0.92;

/// Loudness matching for Shrike's own audio track, from `shrike.ini`:
/// `audio.target_lufs` (default -14), `audio.gain_db` (default 0) and
/// `audio.normalize` (`off` disables it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessConfig {
    pub target_lufs: f64,
    pub gain_db: f64,
    pub enabled: bool,
}

impl Default for LoudnessConfig {
    fn default() -> Self {
        Self {
            target_lufs: TARGET_LUFS,
            gain_db: 0.0,
            enabled: true,
        }
    }
}

/// One normalized RBJ biquad (direct form II transposed).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    /// The +4 dB high shelf of ITU-R BS.1770's K-weighting (1500 Hz, Q=0.705).
    fn shelf(fs: f64) -> Self {
        let (a, q) = (10f64.powf(4.0 / 40.0), 0.705);
        let w0 = 2.0 * std::f64::consts::PI * 1500.0 / fs;
        let cosw = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let sq = a.sqrt();
        let b0 = a * ((a + 1.0) + (a - 1.0) * cosw + 2.0 * sq * alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cosw);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cosw - 2.0 * sq * alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cosw + 2.0 * sq * alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cosw);
        let a2 = (a + 1.0) - (a - 1.0) * cosw - 2.0 * sq * alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            ..Self::default()
        }
    }

    /// The RLB high-pass of ITU-R BS.1770's K-weighting (38.135 Hz, Q=0.5003).
    fn highpass(fs: f64) -> Self {
        let (w0, q) = (2.0 * std::f64::consts::PI * 38.13547087602444 / fs, 0.5003270373238773);
        let (cosw, alpha) = (w0.cos(), w0.sin() / (2.0 * q));
        let b0 = (1.0 + cosw) / 2.0;
        let b1 = -(1.0 + cosw);
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cosw;
        let a2 = 1.0 - alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            ..Self::default()
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x
            + self.b1 * self.x1
            + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A smooth saturator: unchanged below `LIMIT_KNEE`, asymptotically <= 1.0.
fn soft_limit(v: f32) -> f32 {
    let a = v.abs();
    if a <= LIMIT_KNEE {
        return v;
    }
    let head = 1.0 - LIMIT_KNEE;
    v.signum() * (LIMIT_KNEE + head * ((a - LIMIT_KNEE) / head).tanh())
}

/// Streaming BS.1770-gated loudness matching: K-weight every channel, measure
/// 400 ms blocks, track a gated short-term loudness estimate and apply a
/// smoothed gain that brings the source to `target_lufs` (+ optional trim).
struct Loudness {
    cfg: LoudnessConfig,
    channels: usize,
    filters: Vec<(Biquad, Biquad)>,
    block_len: usize,
    frames: usize,
    sum_sq: f64,
    estimate: Option<f64>,
    blocks: u32,
    gain_db: f64,
}

impl Loudness {
    fn new(cfg: LoudnessConfig, rate: f64, channels: usize) -> Self {
        let rate = rate.max(8000.0);
        let filters = (0..channels).map(|_| (Biquad::shelf(rate), Biquad::highpass(rate))).collect();
        Self {
            cfg,
            channels,
            filters,
            block_len: ((rate * BLOCK_S).round() as usize).max(1),
            frames: 0,
            sum_sq: 0.0,
            estimate: None,
            blocks: 0,
            // Start 3 dB below the trim so the first 400 ms never blasts.
            gain_db: (-3.0f64).clamp(MIN_GAIN_DB, MAX_GAIN_DB) + cfg.gain_db,
        }
    }

    /// Feed one interleaved sample of channel `ch`, returning its output sample.
    fn sample(&mut self, x: f32, ch: usize) -> f32 {
        if let Some((shelf, hp)) = self.filters.get_mut(ch) {
            let k = hp.process(shelf.process(x as f64));
            self.sum_sq += k * k;
        }
        if ch == 0 {
            self.frames += 1;
            if self.frames >= self.block_len {
                self.commit_block();
            }
        }
        soft_limit(x * (10f64.powf(self.gain_db / 20.0) as f32))
    }

    fn commit_block(&mut self) {
        let n = (self.frames * self.channels).max(1) as f64;
        let lufs = -0.691 + 10.0 * (self.sum_sq / n).max(1e-12).log10();
        if lufs > ABS_GATE_LUFS {
            // Converge quickly at the start, then follow the song gently.
            let alpha = if self.blocks < 3 { 0.5 } else { 0.15 };
            self.estimate = Some(match self.estimate {
                Some(prev) => prev + alpha * (lufs - prev),
                None => lufs,
            });
            let target = (self.cfg.target_lufs - self.estimate.unwrap_or(lufs))
                .clamp(MIN_GAIN_DB, MAX_GAIN_DB)
                + self.cfg.gain_db;
            // Faster attack than release: a sudden loud passage is turned down
            // at once, quiet passages recover slowly instead of pumping.
            let step = if target < self.gain_db { 3.0 } else { 1.0 };
            self.gain_db += (target - self.gain_db).clamp(-step, step);
        }
        self.blocks += 1;
        self.frames = 0;
        self.sum_sq = 0.0;
    }
}

/// Wraps a source, matches its loudness to the game's radio and copies its mono
/// mix into a [`Ring`] for the visualizer.
struct Tap<S> {
    inner: S,
    ring: Arc<Mutex<Ring>>,
    channels: usize,
    next_ch: usize,
    sum: f32,
    loudness: Option<Loudness>,
}

impl<S: rodio::Source> Tap<S> {
    fn new(inner: S, ring: Arc<Mutex<Ring>>, cfg: LoudnessConfig) -> Self {
        let channels = inner.channels().get().max(1) as usize;
        let loudness = cfg
            .enabled
            .then(|| Loudness::new(cfg, inner.sample_rate().get() as f64, channels));
        Self {
            inner,
            ring,
            channels,
            next_ch: 0,
            sum: 0.0,
            loudness,
        }
    }
}

impl<S: rodio::Source> Iterator for Tap<S> {
    type Item = S::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let raw = self.inner.next()?;
        let s = match &mut self.loudness {
            Some(l) => l.sample(raw as f32, self.next_ch),
            None => raw,
        };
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
    /// Route this track into the game's radio instead of the output device
    /// (it keeps playing/muted so the clock and spectrum stay live).
    Radio(bool),
}

/// The one output device of the process: every [`Audio`] track mixes into it.
/// Opened lazily on the first `connect` (so a session that never plays
/// anything never opens the device).
pub struct Mixer {
    sink: Mutex<Option<rodio::stream::MixerDeviceSink>>,
    config: Mutex<LoudnessConfig>,
}

impl Mixer {
    pub fn new() -> Arc<Mixer> {
        Self::with_config(LoudnessConfig::default())
    }

    pub fn with_config(cfg: LoudnessConfig) -> Arc<Mixer> {
        Arc::new(Mixer {
            sink: Mutex::new(None),
            config: Mutex::new(cfg),
        })
    }

    /// Update the loudness target before new tracks are opened.
    pub fn set_config(&self, cfg: LoudnessConfig) {
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    }

    pub fn config(&self) -> LoudnessConfig {
        *self.config.lock().unwrap_or_else(|e| e.into_inner())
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
            config: Mutex::new(LoudnessConfig::default()),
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
    /// This track's radio-route owner token (see [`radio_inject`]).
    token: u64,
}

impl Audio {
    pub fn new(mixer: Arc<Mixer>) -> Audio {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(AudioState::default()));
        let ring = Arc::new(Mutex::new(Ring::new()));
        let token = radio_inject::next_token();
        let thread_state = state.clone();
        let thread_ring = ring.clone();
        let thread_mixer = mixer.clone();
        let cfg = mixer.config();
        let _ = std::thread::Builder::new()
            .name("shrike-audio".to_string())
            .spawn(move || run(rx, thread_state, thread_ring, thread_mixer, cfg, token));
        Audio {
            tx,
            state,
            ring,
            mixer,
            path: Mutex::new(None),
            token,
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

    /// Route this track's audio into the game's radio (the wave player hook)
    /// instead of the output device. With `false` it plays through the
    /// default output device again. Returns `Ok(true)` while routed, `Ok(false)`
    /// when unrouted, `Err` when the hook cannot be installed (the track then
    /// keeps playing through the device untouched).
    pub fn set_radio_route(&self, on: bool) -> Result<bool, String> {
        if on {
            radio_inject::install()?;
            radio_inject::refresh_stations();
            radio_inject::set_owner(self.token);
            let _ = self.tx.send(Cmd::Radio(true));
            Ok(true)
        } else {
            radio_inject::clear_owner(self.token);
            let _ = self.tx.send(Cmd::Radio(false));
            Ok(false)
        }
    }

    /// True while this track's frames are routed into the game's radio.
    pub fn radio_routed(&self) -> bool {
        radio_inject::owns(self.token)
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

/// Wraps the 48 kHz stereo stream: as the output mixer pulls samples, each
/// frame is pushed into the game-radio ring while this track owns it.
struct Route<S> {
    inner: S,
    token: u64,
    left: f32,
    have_left: bool,
}

impl<S: rodio::Source<Item = f32>> Route<S> {
    fn new(inner: S, token: u64) -> Self {
        Self {
            inner,
            token,
            left: 0.0,
            have_left: false,
        }
    }
}

impl<S: rodio::Source<Item = f32>> Iterator for Route<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let s = self.inner.next()?;
        if self.have_left {
            let l = self.left;
            self.have_left = false;
            if radio_inject::owns(self.token) {
                radio_inject::push_frame(l, s);
            }
        } else {
            self.left = s;
            self.have_left = true;
        }
        Some(s)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<S: rodio::Source<Item = f32>> rodio::Source for Route<S> {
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

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.have_left = false;
        radio_inject::reset_ring();
        self.inner.try_seek(pos)
    }
}

fn run(
    rx: Receiver<Cmd>,
    state: Arc<Mutex<AudioState>>,
    ring: Arc<Mutex<Ring>>,
    mixer: Arc<Mixer>,
    loudness: LoudnessConfig,
    token: u64,
) {
    use rodio::{Decoder, Player, Source};

    let mut sink: Option<Player> = None;
    let mut muted = false;
    let mut radio = false;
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
                k.set_volume(if muted || radio { 0.0 } else { 1.0 });
                let decoded = std::fs::File::open(&path)
                    .ok()
                    .and_then(|f| Decoder::try_from(f).ok());
                match decoded {
                    Some(src) => {
                        let duration = src.total_duration().map(|d| d.as_secs_f64()).unwrap_or(0.0);
                        let rate = src.sample_rate().get() as f32;
                        ring.lock().unwrap_or_else(|e| e.into_inner()).reset(rate);
                        // 48 kHz stereo for the game-radio ring (the output
                        // mixer resamples from it to the device's rate).
                        let tap = Tap::new(src, ring.clone(), loudness);
                        let uniform = rodio::source::UniformSourceIterator::new(
                            tap,
                            rodio::ChannelCount::new(2).unwrap(),
                            rodio::SampleRate::new(48_000).unwrap(),
                        );
                        k.append(Route::new(uniform, token));
                        if radio_inject::owns(token) {
                            radio_inject::reset_ring();
                        }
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
                if radio_inject::owns(token) {
                    radio_inject::reset_ring();
                }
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
                radio_inject::clear_owner(token);
                radio = false;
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
                    k.set_volume(if muted || radio { 0.0 } else { 1.0 });
                }
            }
            Cmd::Radio(on) => {
                radio = on;
                if let Some(k) = sink.as_ref() {
                    k.set_volume(if muted || radio { 0.0 } else { 1.0 });
                }
                radio_inject::reset_ring();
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
    fn k_weighting_matches_the_bs1770_shelf_at_48k() {
        // ITU-R BS.1770 pre-filter's first coefficient at 48 kHz.
        let shelf = Biquad::shelf(48000.0);
        assert!((shelf.b0 - 1.53512486).abs() < 0.001);
        assert!((shelf.a1 + 1.69065929).abs() < 0.001);
        let hp = Biquad::highpass(48000.0);
        assert!((hp.a2 - 0.99007225).abs() < 0.001);
    }

    #[test]
    fn loud_source_is_brought_down_to_the_target_loudness() {
        let cfg = LoudnessConfig::default();
        let mut l = Loudness::new(cfg, 48000.0, 2);
        // A 0 dBFS stereo sine: raw RMS is -3 dBFS, K-weighted around -1.4 LUFS,
        // i.e. ~12.6 LU hotter than a -14 LUFS radio track.
        let mut phase = 0.0f64;
        let mut sum = 0.0f64;
        let n = 48000 * 4; // 4 s: 10 blocks, settled after the fast attack
        for i in 0..n {
            let v = (2.0 * std::f64::consts::PI * 1000.0 * phase / 48000.0).sin() as f32;
            phase += 1.0;
            let a = l.sample(v, 0);
            let b = l.sample(v, 1);
            if i >= 48000 * 2 {
                sum += (a as f64) * (a as f64);
                let _ = b;
            }
        }
        let rms = (sum / (48000.0 * 2.0)).sqrt();
        let dbfs = 20.0 * rms.log10();
        // Full-scale input (~-3 dBFS) must land near -14 dBFS.
        assert!((-16.0..=-12.0).contains(&dbfs), "normalized level {dbfs:.2} dBFS");
        assert_eq!(soft_limit(5.0), 1.0);
        assert_eq!(soft_limit(-5.0), -1.0);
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
