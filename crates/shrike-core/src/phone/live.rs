//! The frames the raster worker drew, for the dev page.
//!
//! The worker rasterizes on its own thread and blends between ticks at
//! ~60 Hz (see the glass `AsyncRaster`). The dev page shows the render
//! thread's output instead of re-drawing the tick's op lists: the worker
//! publishes every frame it drew here and `/phone.frames` streams them to
//! the browser.
//!
//! Nothing is kept while no page watches (`watchers` is 0): the worker's
//! [`LiveFrames::publish`] is a single atomic load then.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct LiveState {
    /// Bumped on every frame published.
    seq: u64,
    width: u32,
    height: u32,
    /// RGBA pixels of the newest frame.
    pixels: Arc<[u8]>,
}

/// A picture the glass draws over the screen picture (a video layer): the
/// rect in screen pixels and its RGBA pixels.
#[derive(Clone)]
pub struct LiveOverlay {
    pub id: u64,
    pub serial: u64,
    /// Pixel size of `rgba`.
    pub pw: u32,
    pub ph: u32,
    /// Destination rect in screen pixels.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Arc<[u8]>,
}

pub struct LiveFrames {
    state: Mutex<LiveState>,
    wake: Condvar,
    /// The video layers over the screen picture, as the tick last published
    /// them (the screen picture excludes them).
    overlays: Mutex<Vec<LiveOverlay>>,
    /// Pages streaming the frames right now.
    watchers: AtomicUsize,
    /// The worker is up and is expected to push frames; cleared when it is
    /// off (then the page falls back to the tick's ops).
    enabled: AtomicBool,
}

impl Default for LiveFrames {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveFrames {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(LiveState::default()),
            wake: Condvar::new(),
            overlays: Mutex::new(Vec::new()),
            watchers: AtomicUsize::new(0),
            enabled: AtomicBool::new(false),
        }
    }

    /// The worker is up and will push frames.
    pub fn enable(&self) {
        self.enabled.store(true, Ordering::SeqCst);
    }

    /// The worker is off: no frames will come.
    pub fn disable(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    /// True while frames are to be expected.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// True while a page streams from here (the worker only copies frames
    /// and the tick only keeps the video layers then).
    pub fn is_watched(&self) -> bool {
        self.watchers.load(Ordering::SeqCst) > 0
    }

    /// The tick published the video layers drawn over the screen picture.
    /// A no-op while nobody watches.
    pub fn publish_overlays(&self, layers: Vec<LiveOverlay>) {
        if self.watchers.load(Ordering::SeqCst) == 0 {
            return;
        }
        *self.overlays.lock().unwrap_or_else(|e| e.into_inner()) = layers;
    }

    /// The video layers as last published.
    pub fn overlays(&self) -> Vec<LiveOverlay> {
        self.overlays
            .lock()
            .map(|layers| layers.clone())
            .unwrap_or_default()
    }

    /// Start watching: the worker keeps a copy of every frame until the guard
    /// is dropped.
    pub fn watch(&self) -> Watch<'_> {
        self.watchers.fetch_add(1, Ordering::SeqCst);
        Watch(self)
    }

    /// The worker pushed a frame to the game: `width` x `height` RGBA8. A
    /// no-op while nobody watches (or for a malformed frame).
    pub fn publish(&self, width: u32, height: u32, rgba: &[u8]) {
        if self.watchers.load(Ordering::SeqCst) == 0 {
            return;
        }
        if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.seq = state.seq.wrapping_add(1);
        state.width = width;
        state.height = height;
        state.pixels = Arc::from(rgba);
        drop(state);
        self.wake.notify_all();
    }

    /// Waits until a frame newer than `seen` is published (at most
    /// `timeout`). Returns `(seq, width, height, pixels)`; `None` on timeout.
    pub fn wait(&self, seen: u64, timeout: Duration) -> Option<(u64, u32, u32, Arc<[u8]>)> {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if state.seq != seen && !state.pixels.is_empty() {
                return Some((state.seq, state.width, state.height, state.pixels.clone()));
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (guard, _) = self
                .wake
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            state = guard;
        }
    }
}

/// Ends the watch on the frames when the page's stream closes.
pub struct Watch<'a>(&'a LiveFrames);

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        self.0.watchers.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_while_nobody_watches() {
        let frames = LiveFrames::new();
        frames.publish(2, 2, &[1u8; 16]);
        assert!(frames.wait(0, Duration::from_millis(10)).is_none());
        let _watch = frames.watch();
        frames.publish(2, 2, &[0u8; 16]);
        let (seq, w, h, pixels) = frames.wait(0, Duration::from_millis(50)).expect("a frame");
        assert_eq!((seq, w, h), (1, 2, 2));
        assert_eq!(pixels.len(), 16);
        // The same frame is not handed out twice.
        assert!(frames.wait(seq, Duration::from_millis(10)).is_none());
    }

    #[test]
    fn a_waiting_page_is_woken_by_the_next_frame() {
        let frames = Arc::new(LiveFrames::new());
        let _watch = frames.watch();
        let waiter = frames.clone();
        let handle = std::thread::spawn(move || waiter.wait(0, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(30));
        frames.publish(1, 1, &[9, 9, 9, 9]);
        let (seq, w, h, pixels) = handle.join().unwrap().expect("woken");
        assert_eq!((seq, w, h), (1, 1, 1));
        assert_eq!(&*pixels, &[9, 9, 9, 9]);
    }
}
