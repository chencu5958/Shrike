//! The display pipeline's layers. Each layer is its own type with its own
//! entry point so it can be tested and replaced on its own: the raster layer
//! turns a frame's draw list into RGBA pixels, the upload layer sends them to
//! the game (`upload.rs`), the draw layer puts the picture on the glass
//! (`draw.rs`).
//!
//! The raster layer has two implementations: [`SyncRaster`] (inline on the
//! script thread — the frame is uploaded in the same tick) and
//! [`AsyncRaster`] (a worker thread; the tick submits the frame and uploads
//! the pixels on a later tick, so the script thread never waits for the
//! raster).
//!
//! `RasterJob::dirty` is the dirty-region entry point: the same job is what a
//! dirty/in-place upload layer will read later — no layer change is needed to
//! add one.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use shrike_core::raster::{self, DirtyBox};
use shrike_core::phone::LiveFrames;
use shrike_core::ui::{DrawCmd, ImageUpload};

use super::{GLASS_H, GLASS_W};

/// One frame for the raster layer.
pub struct RasterJob {
    /// The frame hash: what the job is. The tick uploads a finished frame
    /// only for the hash it is still waiting for.
    pub hash: u64,
    pub cmds: Vec<DrawCmd>,
    pub images: Vec<ImageUpload>,
    /// Repaint only this box (the pixels already show these commands outside
    /// it); `None` repaints the whole frame.
    pub dirty: Option<DirtyBox>,
}

/// The raster layer: a command list in, RGBA pixels out.
pub trait RasterLayer: Send {
    /// Draw `job` into `pixels` (GLASS_W x GLASS_H RGBA8). Returns how long
    /// the raster took.
    fn raster(&mut self, job: &RasterJob, pixels: &mut Vec<u8>) -> Duration;
}

/// Raster on the calling thread.
pub struct SyncRaster;

impl RasterLayer for SyncRaster {
    fn raster(&mut self, job: &RasterJob, pixels: &mut Vec<u8>) -> Duration {
        let started = Instant::now();
        match job.dirty {
            Some(b) if b.x1 > b.x0 && b.y1 > b.y0 => {
                raster::render_into_partial(&job.cmds, &job.images, GLASS_W, GLASS_H, b, pixels)
            }
            _ => raster::render_into(&job.cmds, &job.images, GLASS_W, GLASS_H, pixels),
        }
        started.elapsed()
    }
}

/// A finished frame from the raster worker.
pub struct RasterDone {
    pub hash: u64,
    /// The pixels (GLASS_W x GLASS_H RGBA8); the tick uploads them through
    /// the game's own `picture_rgba`.
    pub pixels: Vec<u8>,
    pub took: Duration,
}

struct Work {
    job: RasterJob,
    pixels: Vec<u8>,
}

/// Raster on a worker thread. The script thread submits a frame and takes
/// the pixels back on a later tick; one frame is in flight at a time and the
/// pixel buffer travels with the job (no per-frame allocation).
///
/// The worker never talks to the game: it only draws. After it rasterizes a
/// tick's frame it hands the pixels back for the tick's upload, and between
/// two ticks it draws `raster::lerp_cmds` frames at about 60 Hz (blends of
/// the last two tick frames).
///
/// With `frames` (the dev page) every frame the worker drew is published
/// there: the browser shows the render thread's output instead of
/// re-drawing the tick's op lists (`/phone.frames`).
pub struct AsyncRaster {
    tx: Sender<Work>,
    rx: Receiver<RasterDone>,
    inflight: Option<u64>,
}

/// One render step of the worker's blend loop.
const BLEND_STEP: Duration = Duration::from_micros(16_667);
/// Tick intervals outside this range are not blended: a stalled script
/// thread or a fresh frame is shown as it is.
const BLEND_MIN_SPAN: Duration = Duration::from_millis(8);
const BLEND_MAX_SPAN: Duration = Duration::from_millis(250);

impl AsyncRaster {
    /// Starts the worker thread. `None` when the thread cannot be created
    /// (the caller keeps using [`SyncRaster`]).
    pub fn new(
        frames: Option<std::sync::Arc<LiveFrames>>,
    ) -> Option<Self> {
        let (tx, work_rx) = mpsc::channel::<Work>();
        let (done_tx, rx) = mpsc::channel::<RasterDone>();
        // The worker is up: the dev page may stream from here on.
        if let Some(f) = &frames {
            f.enable();
        }
        let spawned = std::thread::Builder::new()
            .name("shrike-raster".to_string())
            .spawn(move || {
                let mut layer = SyncRaster;
                // The last frame's job and when it was drawn: the two ends of
                // the blend while the next tick is on its way.
                let mut prev: Option<RasterJob> = None;
                let mut prev_at = Instant::now();
                // A job that arrived while the worker was blending.
                let mut queued: Option<Work> = None;
                loop {
                    let mut work = match queued.take() {
                        Some(w) => w,
                        None => match work_rx.recv() {
                            Ok(w) => w,
                            Err(_) => break,
                        },
                    };
                    let at = Instant::now();
                    // Always the whole frame: the worker's pixel buffer is not
                    // the previous tick's picture (it is empty after the
                    // worker uploaded a frame itself, or holds a blended
                    // frame from the loop below), so a partial repaint
                    // (`job.dirty`) would leave everything outside the dirty
                    // box stale or uninitialised.
                    work.job.dirty = None;
                    let took = layer.raster(&work.job, &mut work.pixels);
                    // No host call here: the game's GPU queue, textures and
                    // submit gate belong to the script thread. The worker
                    // only draws, publishes the frame to the dev page and
                    // hands the pixels back for the tick's own upload.
                    if let Some(f) = &frames {
                        f.publish(GLASS_W, GLASS_H, &work.pixels);
                    }
                    let pixels = std::mem::take(&mut work.pixels);
                    let done = RasterDone {
                        hash: work.job.hash,
                        pixels,
                        took,
                    };
                    if done_tx.send(done).is_err() {
                        break;
                    }
                    // Between two ticks: the frames between the previous one
                    // (A) and this one (B). B arrived at `at`; over the next
                    // `span` (the interval A took to arrive after the one
                    // before it) alpha goes 0 -> 1 from `at`, so the screen
                    // runs about one tick behind the game but at ~60 Hz
                    // instead of the tick rate. (Measured from the previous
                    // tick's start the interval had always already passed by
                    // the time B was rasterized: no frame was ever blended.)
                    if let Some(p) = &prev {
                        let span = at.saturating_duration_since(prev_at);
                        if span >= BLEND_MIN_SPAN && span <= BLEND_MAX_SPAN {
                            // The tick's pixels went back to the tick; this
                            // buffer is the worker's scratch for the blends.
                            let mut pixels = work.pixels;
                            loop {
                                match work_rx.try_recv() {
                                    Ok(next) => {
                                        queued = Some(next);
                                        break;
                                    }
                                    Err(mpsc::TryRecvError::Empty) => {}
                                    Err(mpsc::TryRecvError::Disconnected) => break,
                                }
                                let elapsed = at.elapsed();
                                if elapsed >= span {
                                    break;
                                }
                                let step_at = Instant::now();
                                let alpha = elapsed.as_secs_f32() / span.as_secs_f32();
                                if let Some(cmds) =
                                    raster::lerp_cmds(&p.cmds, &work.job.cmds, alpha)
                                {
                                    raster::render_into(
                                        &cmds, &work.job.images, GLASS_W, GLASS_H, &mut pixels,
                                    );
                                    // Blended frames go to the dev page
                                    // only: the game draws at its own frame
                                    // rate and its upload stays on the
                                    // script thread.
                                    if let Some(f) = &frames {
                                        f.publish(GLASS_W, GLASS_H, &pixels);
                                    }
                                }
                                let spent = step_at.elapsed();
                                std::thread::sleep(BLEND_STEP.saturating_sub(spent));
                            }
                            work.pixels = pixels;
                        }
                    }
                    prev = Some(work.job);
                    prev_at = at;
                }
            });
        match spawned {
            Ok(_) => Some(Self { tx, rx, inflight: None }),
            Err(_) => None,
        }
    }

    /// Hand a frame to the worker. `pixels` is the buffer to draw into (the
    /// tick's own); it comes back in the finished frame. False when a frame
    /// is still in flight or the worker is gone.
    pub fn submit(&mut self, job: RasterJob, pixels: Vec<u8>) -> bool {
        if self.inflight.is_some() {
            return false;
        }
        let hash = job.hash;
        if self.tx.send(Work { job, pixels }).is_err() {
            return false;
        }
        self.inflight = Some(hash);
        true
    }

    /// The finished frame, if the worker has one (never blocks). Clears the
    /// in-flight slot.
    pub fn take_ready(&mut self) -> Option<RasterDone> {
        match self.rx.try_recv() {
            Ok(done) => {
                self.inflight = None;
                Some(done)
            }
            Err(_) => None,
        }
    }

    /// The hash of the frame in flight, if any.
    pub fn inflight(&self) -> Option<u64> {
        self.inflight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(hash: u64) -> RasterJob {
        RasterJob {
            hash,
            cmds: Vec::new(),
            images: Vec::new(),
            dirty: None,
        }
    }

    #[test]
    fn sync_raster_draws_a_full_frame() {
        let mut layer = SyncRaster;
        let mut pixels = Vec::new();
        let _ = layer.raster(&job(1), &mut pixels);
        assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
    }

    #[test]
    fn async_raster_returns_the_same_pixels_as_the_sync_layer() {
        let mut sync_pixels = Vec::new();
        let _ = SyncRaster.raster(&job(7), &mut sync_pixels);

        let mut layer = AsyncRaster::new(None).expect("worker thread");
        assert!(layer.submit(job(7), Vec::new()));
        assert_eq!(layer.inflight(), Some(7));
        // One frame in flight at a time.
        assert!(!layer.submit(job(8), Vec::new()));

        let deadline = Instant::now() + Duration::from_secs(10);
        let done = loop {
            if let Some(done) = layer.take_ready() {
                break done;
            }
            assert!(Instant::now() < deadline, "the raster worker never finished");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(done.hash, 7);
        assert_eq!(done.pixels, sync_pixels);
        assert_eq!(layer.inflight(), None);
        // The buffer travels back with the job: the next frame reuses it.
        assert!(layer.submit(job(8), done.pixels));
        assert_eq!(layer.inflight(), Some(8));
    }

    #[test]
    fn an_async_job_with_a_dirty_box_still_draws_the_whole_frame() {
        // What the tick sends after the worker uploaded a frame itself: the
        // pixel buffer is empty and the job carries a dirty box. The worker
        // has no previous frame to keep outside the box, so it must draw the
        // whole frame (the rest would be uninitialised memory).
        let cmds = vec![shrike_core::ui::DrawCmd::Rect {
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            color: shrike_core::ui::Color::rgba(0.1, 0.2, 0.3, 1.0),
            rounding: 0.0,
        }];
        let full_job = RasterJob { hash: 1, cmds: cmds.clone(), images: Vec::new(), dirty: None };
        let mut sync_pixels = Vec::new();
        let _ = SyncRaster.raster(&full_job, &mut sync_pixels);

        let mut layer = AsyncRaster::new(None).expect("worker thread");
        let dirty_job = RasterJob {
            hash: 1,
            cmds,
            images: Vec::new(),
            dirty: Some(DirtyBox { x0: 0.0, y0: 0.0, x1: 4.0, y1: 4.0 }),
        };
        assert!(layer.submit(dirty_job, Vec::new()));
        let deadline = Instant::now() + Duration::from_secs(10);
        let done = loop {
            if let Some(done) = layer.take_ready() {
                break done;
            }
            assert!(Instant::now() < deadline, "the raster worker never finished");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(done.pixels, sync_pixels, "the whole frame, not only the dirty box");
    }
}
