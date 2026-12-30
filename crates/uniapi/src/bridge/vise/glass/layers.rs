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
pub struct AsyncRaster {
    tx: Sender<Work>,
    rx: Receiver<RasterDone>,
    inflight: Option<u64>,
}

impl AsyncRaster {
    /// Starts the worker thread. `None` when the thread cannot be created
    /// (the caller keeps using [`SyncRaster`]).
    pub fn new() -> Option<Self> {
        let (tx, work_rx) = mpsc::channel::<Work>();
        let (done_tx, rx) = mpsc::channel::<RasterDone>();
        let spawned = std::thread::Builder::new()
            .name("shrike-raster".to_string())
            .spawn(move || {
                let mut layer = SyncRaster;
                while let Ok(mut work) = work_rx.recv() {
                    let took = layer.raster(&work.job, &mut work.pixels);
                    let done = RasterDone {
                        hash: work.job.hash,
                        pixels: work.pixels,
                        took,
                    };
                    if done_tx.send(done).is_err() {
                        break;
                    }
                }
            });
        match spawned {
            Ok(_) => Some(Self {
                tx,
                rx,
                inflight: None,
            }),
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

        let mut layer = AsyncRaster::new().expect("worker thread");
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
}
