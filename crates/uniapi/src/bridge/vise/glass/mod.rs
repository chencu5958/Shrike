//! Drawing an app screen on the player's own phone glass.
//!
//! The Luau 2.x call screen did this, and it is the only way to be 1:1 with
//! the phone: the game renders the phone as a 3D prop held in the character's
//! hand, so a 2D overlay rectangle never lines up with it. VISE's
//! `docs/re-deep/phone-3d-apps-1.0.2.1.md` (Path B) documents the mechanism:
//! the phone entity carries a render target id, and the entity shader samples
//! that target for the glass. A script may allocate its own target, draw
//! into it and bind it to the entity:
//!
//!  1. find the phone entity: `PLAYER::PLAYER_PED_ID`, then
//!     `MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED` and the entity attached to the
//!     ped's right (then left) hand, matched by `ENTITY::GET_ENTITY_MODEL`;
//!  2. allocate a 690x1206 target (`GRAPHICS::_ALLOCATE_RENDER_TARGET`), the
//!     size the game's own phone apps use;
//!  3. draw the frame into it for a few frames first (`HUD::SET_TEXT_RENDER_ID`
//!     + `GRAPHICS::_DRAW_SCRIPT_SPRITE_WITH_UV`), so the phone never shows an
//!     empty display;
//!  4. bind it to the entity (`GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY`).
//!
//! While the screen is up the binding is checked every tick and put back if the
//! game moved the entity to another target: the game re-binds its own phone
//! screen target whenever it redraws that screen (about once a second while the
//! home is up), so a slower check would let the game's screen show through.
//! When the screen closes the old target is restored and ours is freed
//! (leaving a freed target bound is what makes the phone show nothing
//! afterwards).
//!
//! Pixels come from VISE's own UI kit atlas (`game_atlas`: the game's font
//! glyphs and shapes packed into one picture with a dictionary key and a
//! texture hash), drawn one sprite per rectangle piece or glyph. The game
//! allows 400 script sprites a frame across every script, so the renderer
//! stops at [`SPRITE_BUDGET`] and counts what it dropped.
//!
//! Everything here runs on the script tick thread (`invoke_native` rejects any
//! other thread).

use std::time::{Duration, Instant};
use std::collections::HashMap;

use super::abi::VISE_LOG_INFO;
use super::gameui::{AtlasPoll, GameAtlas};
use super::host::{ViseHost, gameui};
use shrike_core::Host;
use shrike_core::raster;
use super::native::{self, Handle, NativeCall};
use shrike_core::ui::{
    ALIGN_CENTER, ALIGN_RIGHT, Color, DrawCmd, SharedUi, WEIGHT_BOLD, WEIGHT_SEMIBOLD,
};

/// The phone display's pixel size: the size the game's own phone apps use.
pub const GLASS_W: u32 = 690;
pub const GLASS_H: u32 = 1206;
/// Frames drawn into the target before it is bound to the phone. One: the
/// picture is uploaded and drawn into the target before the bind in the same
/// tick, so the phone shows our screen from the first frame instead of the
/// game's own screen.
const WARM_FRAMES: u32 = 1;
/// Script sprites a frame may use (the game's list holds 400 for every script).
pub const SPRITE_BUDGET: u32 = 360;
/// Seconds between tile registration attempts.
const TILE_RETRY_S: f64 = 2.0;
/// Log every this many times the game's own target was put back over (the
/// first one is always logged).
const REASSERT_LOG_EVERY: u32 = 60;
/// The game's default script draw order (above the HUD).
const DRAW_ORDER: i32 = 4;
/// The picture name the screen image is uploaded under (its texture hash is
/// `joaat` of this name).
const GLASS_PICTURE: &str = "shrike_phone_glass";
/// Seconds between "N screen upload(s)" log lines (only when N > 0).
const UPLOAD_LOG_S: f64 = 5.0;
/// A rasterized frame that takes longer than this keeps the previous good
/// picture instead of uploading (VISE's own `raster_frame` uses 8 ms).
const RASTER_BUDGET: Duration = Duration::from_millis(8);

/// A duration in microseconds, saturating (the debug pages show u32 µs).
fn micros(d: Duration) -> u32 {
    d.as_micros().min(u32::MAX as u128) as u32
}
/// After this many frames in a row went over the raster budget the next one
/// is uploaded anyway: a slow raster is better than a screen that never moves.
const MAX_BUDGET_SKIPS: u32 = 3;
/// Minimum time between two screen-picture uploads.
///
/// OFF by default: the glass uploads every frame the tick asks for (up to 60
/// a second). It used to be 24 ms (~41 fps) because every upload made the
/// game create a fresh texture from its heap and free the previous one while
/// the render thread could still be drawing with it (the game crashed
/// 0xC0000005 under frame generation). The upload is the game's own
/// `picture_rgba` path, run on the tick thread. The old 24 ms window only
/// cost animation frames: a 240 ms entrance got about 10 of them, and every
/// dropped frame made the next one land on a different phase. Kept as a knob
/// (`with_upload_interval`) for tests and for tuning; if texture churn ever
/// comes back, set it to 16-24 ms here.
const MIN_UPLOAD_INTERVAL: Duration = Duration::ZERO;
/// Counts of the last frame drawn on the glass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlassStats {
    pub sprites: u32,
    pub dropped: u32,
}

/// State of the phone display target on the script thread.
pub struct PhoneDisplay {
    /// Render target id, -1 when none is allocated.
    rt: i32,
    /// The phone entity the target belongs to.
    ent: Handle,
    /// True once the target is bound to `ent`.
    bound: bool,
    /// The target `ent` had before we bound ours (restored on detach).
    was: i32,
    /// Frames drawn before binding.
    warm: u32,
    /// True from a detach until the first frame of the next opening is
    /// uploaded: that frame goes up whole, even if its raster is slow or its
    /// pixels look like the last upload (the picture from the previous
    /// opening must not be shown).
    fresh: bool,
    /// True while the app screen is mirrored on the in-game phone (the dev
    /// page's switch; default on).
    mirror: bool,
    /// Times the game's own target was found on the phone again (throttled
    /// log: the first and then every [`REASSERT_LOG_EVERY`]).
    reasserts: u32,
    /// Failed attaches so far (stop trying after a few).
    fails: u32,
    /// UI kit atlas; fetched lazily, retried while VISE is still building it.
    atlas: Option<GameAtlas>,
    atlas_next: f64,
    atlas_logged: bool,
    /// Last frame's sprite counts.
    pub stats: GlassStats,
    /// Whether the last tick had the screen on the glass.
    pub on_glass: bool,
    /// Dropped sprites of the previous frame (to log the first drop only).
    last_dropped: u32,
    /// Logged that the host has no native bridge.
    told_no_natives: bool,
    /// The screen image (GLASS_W x GLASS_H RGBA8) and the hash of the frame
    /// it was rasterized from. One canonical buffer: it always shows exactly
    /// what the last uploaded picture shows (the partial repaint path
    /// depends on it — see `upload_frame`).
    pixels: Vec<u8>,
    frame_hash: u64,
    /// A copy of the last uploaded screen image: the dedup reference for a
    /// changed draw list that rasterizes to the same pixels. A copy, never
    /// a swapped buffer — see `upload_frame`.
    uploaded: Vec<u8>,
    /// Screen uploads since the last "N upload(s)" log line and its time.
    uploads: u32,
    /// Frames the raster worker drew since the last log line (blended
    /// frames between ticks excluded).
    worker_frames: u32,
    uploads_at: f64,
    /// Video-layer picture uploads since the last log line, and the serial of
    /// the last one (diagnostics: is the module's frame still arriving?).
    video_uploads: u32,
    video_last_serial: u64,
    /// Picture key of the uploaded screen image.
    picture_key: Option<u64>,
    /// True when the host refused a screen picture: the atlas sprites remain.
    picture_failed: bool,
    told_picture: bool,
    /// Draw ops of the screen the picture log line was written for.
    told_ops: usize,
    /// Video layers the picture log line was written for (the line changes
    /// when their count does).
    told_sprites_len: usize,
    /// A frame may take this long to rasterize; past it the previous good
    /// picture stays (tests shorten it).
    raster_budget: Duration,
    /// Minimum time between two picture uploads (tests set it to zero).
    upload_interval: Duration,
    /// When the last screen picture went up.
    last_upload: Option<Instant>,
    /// Frames kept back because rasterizing took longer than the budget.
    pub budget_skips: u32,
    /// Skipped frames in a row (reset when a frame goes up).
    over_budget_run: u32,
    /// Logged that a frame went over the raster budget.
    told_budget: bool,
    /// Logged that script sprites reached the warning level (atlas path).
    told_sprites: bool,
    /// Uploads a picture (`picture_rgba` by default; tests substitute). The
    /// screen picture and the video layers share this channel.
    picture_upload: Option<Box<dyn Fn(&str, u32, u32, &[u8]) -> Option<u64>>>,
    /// Video layers of the last processed frame, drawn over the screen
    /// picture: (image id, picture key, name, x, y, w, h) in glass pixels.
    /// They persist across throttled ticks like [`PhoneDisplay::picture_key`].
    video_sprites: Vec<(u64, u64, String, u32, u32, u32, u32)>,
    /// Per video image: (serial, rect, picture key, picture name) of the
    /// last upload. A video image whose serial and rect did not change is
    /// not uploaded again; its recorded key keeps drawing. The serial is the
    /// image's own version (`ImageUpload::serial`), so one advancing video
    /// never forces another up.
    video_state: HashMap<u64, (u64, (u32, u32, u32, u32), u64, String)>,
    /// The draw commands and image list the pixels buffer currently shows:
    /// the previous frame for [`raster::dirty_box`] (a partial repaint skips
    /// everything outside the changed region; the upload stays the whole
    /// picture). Image entries share their pixels via `Arc` — cloning the
    /// list is reference counts, not megabytes.
    prev_cmds: Vec<DrawCmd>,
    prev_images: Vec<shrike_core::ui::ImageUpload>,
    /// The raster layer's worker, when the async layer is on (`None`: the
    /// raster runs inline on the script thread).
    async_raster: Option<layers::AsyncRaster>,
    /// The dev page's view of the worker's frames (`with_live_frames`): the
    /// worker publishes every frame it pushed to the game into it.
    live_frames: Option<std::sync::Arc<shrike_core::phone::LiveFrames>>,
    /// The hash of the frame the raster worker is drawing, if any.
    pending_hash: Option<u64>,
    /// The commands and images of that frame: what its pixels show, so the
    /// next partial repaint diffs against the right frame.
    pending_cmds: Vec<DrawCmd>,
    pending_images: Vec<shrike_core::ui::ImageUpload>,
    /// Timings of the last [`PhoneDisplay::tick`] (shown by the debug pages).
    pub timing: DisplayTiming,
}

/// What the last [`PhoneDisplay::tick`] spent its time on, in microseconds
/// from the start of that tick (all zero until it ran).
#[derive(Clone, Copy, Default, Debug)]
pub struct DisplayTiming {
    /// The whole tick (copying the draw list, hashing, raster, upload, draw).
    pub total_us: u32,
    /// Rasterizing the screen picture (whole or the changed region).
    pub raster_at_us: u32,
    pub raster_us: u32,
    /// The picture upload into the game (`picture_rgba`).
    pub upload_at_us: u32,
    pub upload_us: u32,
}

impl Default for PhoneDisplay {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneDisplay {
    pub fn new() -> Self {
        Self {
            rt: -1,
            ent: Handle::default(),
            bound: false,
            was: -1,
            warm: 0,
            fresh: false,
            mirror: true,
            reasserts: 0,
            fails: 0,
            atlas: None,
            atlas_next: 0.0,
            atlas_logged: false,
            stats: GlassStats::default(),
            on_glass: false,
            last_dropped: 0,
            told_no_natives: false,
            pixels: Vec::new(),
            frame_hash: u64::MAX,
            uploaded: Vec::new(),
            uploads: 0,
            worker_frames: 0,
            uploads_at: 0.0,
            video_uploads: 0,
            video_last_serial: 0,
            picture_key: None,
            picture_failed: false,
            told_picture: false,
            told_ops: 0,
            told_sprites_len: 0,
            raster_budget: RASTER_BUDGET,
            upload_interval: MIN_UPLOAD_INTERVAL,
            last_upload: None,
            budget_skips: 0,
            over_budget_run: 0,
            told_budget: false,
            told_sprites: false,
            picture_upload: None,
            video_sprites: Vec::new(),
            video_state: HashMap::new(),
            prev_cmds: Vec::new(),
            prev_images: Vec::new(),
            async_raster: None,
            live_frames: None,
            pending_hash: None,
            pending_cmds: Vec::new(),
            pending_images: Vec::new(),
            timing: DisplayTiming::default(),
        }
    }

    /// True while our target is bound to the phone.
    pub fn is_on_glass(&self) -> bool {
        self.bound
    }

    /// True while the app screen is mirrored on the in-game phone (default).
    /// Off: the dev page shows the screen itself and the in-game phone keeps
    /// its own target (nothing is uploaded or drawn there).
    pub fn mirror(&self) -> bool {
        self.mirror
    }

    /// Turn mirroring the app screen on the in-game phone on / off.
    pub fn set_mirror(&mut self, on: bool) {
        self.mirror = on;
    }

    /// Use `upload` instead of `picture_rgba` for every picture upload: the
    /// screen image and the video layers (tests). The arguments are the
    /// picture name, its width, its height and the RGBA pixels.
    pub fn with_picture(
        mut self,
        upload: impl Fn(&str, u32, u32, &[u8]) -> Option<u64> + 'static,
    ) -> Self {
        self.picture_upload = Some(Box::new(upload));
        self
    }

    /// Use `budget` as the raster time limit (tests).
    pub fn with_raster_budget(mut self, budget: Duration) -> Self {
        self.raster_budget = budget;
        self
    }

    /// Use `interval` as the minimum time between two picture uploads (tests).
    pub fn with_upload_interval(mut self, interval: Duration) -> Self {
        self.upload_interval = interval;
        self
    }

    /// Rasterize on the `shrike-raster` worker thread: the tick submits a
    /// frame and uploads it on a later tick. Falls back to the inline raster
    /// when the worker thread cannot be created.
    pub fn with_async_raster(mut self, on: bool) -> Self {
        if on {
            // The worker is a render thread on its own (like the preview's):
            // it never talks to the game. It rasterizes and blends the
            // tick's frames and publishes them to the dev page; the tick
            // uploads the pixels through the game's own `picture_rgba`.
            self.async_raster = layers::AsyncRaster::new(self.live_frames.clone());
        } else {
            self.async_raster = None;
        }
        self
    }

    /// The dev page shows the worker's frames (`/phone.frames`): every frame
    /// the worker pushes to the game is published into `frames`. Only the
    /// async raster with the in-place upload produces such frames.
    pub fn with_live_frames(
        mut self,
        frames: std::sync::Arc<shrike_core::phone::LiveFrames>,
    ) -> Self {
        self.live_frames = Some(frames);
        self
    }

    /// Change the raster time limit.
    pub fn set_raster_budget(&mut self, budget: Duration) {
        self.raster_budget = budget;
    }

    /// Pre-seed the atlas (tests: there is no VISE host to ask).
    pub fn with_atlas(mut self, atlas: GameAtlas) -> Self {
        self.atlas = Some(atlas);
        self
    }

    /// One tick: `live` is true when an extension drew a screen this tick.
    /// `frame` is the phone glass draw list (coordinates in display pixels,
    /// `GLASS_W` x `GLASS_H`). Returns true when the screen is on the glass.
    pub fn tick(&mut self, host: &ViseHost, now: f64, live: bool, frame: &SharedUi) -> bool {
        let started = Instant::now();
        self.timing = DisplayTiming::default();
        let on = self.tick_inner(host, now, live, frame);
        self.timing.total_us = micros(started.elapsed());
        on
    }

    fn tick_inner(&mut self, host: &ViseHost, now: f64, live: bool, frame: &SharedUi) -> bool {
        let tick_start = Instant::now();
        if !self.mirror {
            // The dev page asked for the screen itself: give the phone its
            // own target back (once) and stay off it.
            if self.on_glass || self.bound {
                self.detach(host, now);
            }
            self.on_glass = false;
            return false;
        }
        if !live {
            self.detach(host, now);
            self.on_glass = false;
            return false;
        }
        let (cmds_all, images, images_generation) = {
            let f = frame.lock().unwrap_or_else(|e| e.into_inner());
            (
                f.cmds.clone(),
                if f.images.is_empty() { Vec::new() } else { f.images.clone() },
                f.images_generation,
            )
        };
        if cmds_all.is_empty() {
            self.detach(host, now);
            self.on_glass = false;
            return false;
        }
        // Video frames draw as their own pictures over the screen picture: a
        // video frame changes every tick, and compositing it would re-upload
        // the whole screen each time. The screen picture's commands and hash
        // exclude them, so static chrome is not retransmitted while the video
        // advances.
        let (cmds, video_layers) = raster::split_video(&cmds_all, &images);
        if !host.capabilities().native_invoke {
            if !self.told_no_natives {
                self.told_no_natives = true;
                host.log(
                    VISE_LOG_INFO,
                    "phone display: the host has no native bridge (query_capability(\"natives\") is 0): no phone screen",
                );
            }
            return false;
        }
        // Picture path (one sprite a frame, no sprite budget): rasterize the
        // frame on the CPU, upload it as one game picture (`picture_rgba`
        // replaces the picture of that name in place) and draw that picture
        // full screen into the phone's target. Every changed frame goes up
        // whole: one texture swapped at once, so a frame can never show two
        // frames side by side (a 4 x 6 tile grid of separate pictures showed
        // up as flashing blocks with frame generation on).
        let mut picture: Option<GlassStats> = None;
        if !self.picture_failed {
            // The image list is part of the frame: a video frame replaces its
            // image in place, so the generation has to change the hash too.
            // The video layers are NOT part of this hash: they go up as their
            // own small pictures below, every tick their pixels change, so a
            // 60 fps video is not held back by the screen picture's rate
            // limit (and a static screen is not re-uploaded while it plays).
            let hash = raster::frame_hash(&cmds)
                ^ images_generation.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            // Rate limit: until the next upload slot the previous good
            // picture stays on the glass. The frame hash is left alone, so
            // the frame is rasterized and uploaded at the next chance; the
            // first frame of an opening is never held back.
            let throttled = !self.fresh
                && self.picture_key.is_some()
                && self.upload_interval > Duration::ZERO
                && self
                    .last_upload
                    .map(|t| t.elapsed() < self.upload_interval)
                    .unwrap_or(false);
            // The async raster layer: a finished frame for the hash the tick
            // is waiting for is uploaded here; the next frame goes to the
            // worker once the pixel buffer is back.
            if let Some(mut layer) = self.async_raster.take() {
                let mut ready: Option<(u64, Duration)> = None;
                if let Some(done) = layer.take_ready() {
                    let (done_hash, done_took) = (done.hash, done.took);
                    self.pixels = done.pixels;
                    if Some(done_hash) == self.pending_hash {
                        self.pending_hash = None;
                        ready = Some((done_hash, done_took));
                    } else {
                        // A frame nobody waited for: its pixels are in the
                        // buffer now, but prev_cmds still describes the last
                        // uploaded picture. Repaint whole next time, or a
                        // partial repaint would keep this frame's ghosts.
                        self.prev_cmds.clear();
                        self.prev_images.clear();
                    }
                }
                if let Some((done_hash, took)) = ready {
                    let started = Instant::now();
                    self.timing.raster_at_us = micros(started.duration_since(tick_start));
                    self.timing.raster_us = micros(took);
                    // The frame was rasterized on the worker thread: its
                    // duration does not hold up the game thread, so a slow
                    // frame is uploaded as it is. (The raster budget below
                    // only applies to the synchronous path, where a slow
                    // raster does stall the tick. Dropping a finished worker
                    // frame here only lost animation frames: the glass kept
                    // the previous picture and the next tick started over.)
                    // The finished frame is the one submitted earlier,
                    // not this tick's `cmds`: the pixels show the
                    // pending commands, and the next dirty box must be
                    // diffed against them.
                    self.frame_hash = done_hash;
                    self.prev_cmds = std::mem::take(&mut self.pending_cmds);
                    self.prev_images = std::mem::take(&mut self.pending_images);
                    self.worker_frames = self.worker_frames.saturating_add(1);
                    // The worker only drew it: the game's upload is the
                    // tick's own `picture_rgba`, the same path the
                    // synchronous raster uses.
                    let upload_started = Instant::now();
                    self.upload_frame(host);
                    self.timing.upload_at_us =
                        micros(upload_started.duration_since(tick_start));
                    self.timing.upload_us = micros(upload_started.elapsed());
                }
                let want = self.pending_hash.is_none()
                    && !throttled
                    && (hash != self.frame_hash || self.picture_key.is_none() || self.fresh);
                if want {
                    let dirty = if !self.fresh
                        && self.picture_key.is_some()
                        && self.prev_cmds.len() == cmds.len()
                    {
                        raster::dirty_box(
                            &cmds,
                            &self.prev_cmds,
                            &images,
                            &self.prev_images,
                            GLASS_W,
                            GLASS_H,
                        )
                    } else {
                        None
                    };
                    let job = layers::RasterJob {
                        hash,
                        cmds: cmds.clone(),
                        images: images.clone(),
                        dirty,
                    };
                    if layer.submit(job, std::mem::take(&mut self.pixels)) {
                        self.pending_hash = Some(hash);
                        self.pending_cmds = cmds.clone();
                        self.pending_images = images.clone();
                    }
                }
                self.async_raster = Some(layer);
            }
            if self.async_raster.is_none()
                && !throttled
                && (hash != self.frame_hash || self.picture_key.is_none() || self.fresh)
            {
                let started = Instant::now();
                self.timing.raster_at_us = micros(started.duration_since(tick_start));
                // Partial repaint: when the previous frame's commands are
                // known and the tree shape did not change, only the changed
                // region is repainted (the pixels buffer keeps the rest of
                // the last uploaded frame). The upload stays the whole
                // picture: one atomic texture swap, no tile tearing.
                let dirty = if !self.fresh
                    && self.picture_key.is_some()
                    && self.prev_cmds.len() == cmds.len()
                {
                    raster::dirty_box(
                        &cmds,
                        &self.prev_cmds,
                        &images,
                        &self.prev_images,
                        GLASS_W,
                        GLASS_H,
                    )
                } else {
                    None
                };
                match dirty {
                    Some(b) if b.x1 > b.x0 && b.y1 > b.y0 => {
                        raster::render_into_partial(
                            &cmds, &images, GLASS_W, GLASS_H, b, &mut self.pixels,
                        );
                    }
                    _ => {
                        raster::render_into(&cmds, &images, GLASS_W, GLASS_H, &mut self.pixels);
                    }
                }
                let took = started.elapsed();
                self.timing.raster_us = micros(took);
                // Over the raster budget: keep the previous good picture and
                // leave the hash alone so the frame is tried again next tick.
                // A run of skipped frames ends: a screen that never moves is
                // worse than one slow frame.
                // The first frame of an opening is never kept back: there is
                // no picture of this screen yet.
                let over = took > self.raster_budget && self.picture_key.is_some() && !self.fresh;
                let keep_previous = over && self.over_budget_run < MAX_BUDGET_SKIPS;
                if keep_previous {
                    self.budget_skips = self.budget_skips.saturating_add(1);
                    self.over_budget_run = self.over_budget_run.saturating_add(1);
                    if !self.told_budget {
                        self.told_budget = true;
                        host.log(
                            VISE_LOG_INFO,
                            &format!(
                                "phone display: raster took {} ms (budget {} ms): keeping the previous picture",
                                took.as_millis(),
                                self.raster_budget.as_millis()
                            ),
                        );
                    }
                } else if over && !self.told_budget {
                    self.told_budget = true;
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone display: raster took {} ms (budget {} ms) {MAX_BUDGET_SKIPS} frames in a row: uploading anyway",
                            took.as_millis(),
                            self.raster_budget.as_millis()
                        ),
                    );
                }
                if !keep_previous {
                    self.frame_hash = hash;
                    // The pixels now show exactly this command list (a
                    // partial repaint keeps everything outside the box, which
                    // the equal commands repaint identically anyway).
                    self.prev_cmds = cmds.clone();
                    self.prev_images = images.clone();
                    let upload_started = Instant::now();
                    self.upload_frame(host);
                    self.timing.upload_at_us = micros(upload_started.duration_since(tick_start));
                    self.timing.upload_us = micros(upload_started.elapsed());
                } else {
                    // The pixels were partially written but kept back: the
                    // buffer no longer matches any command list, so the next
                    // chance repaints whole.
                    self.prev_cmds.clear();
                    self.prev_images.clear();
                }
            }
            // The video layers go up every tick their pixels change, whatever
            // the screen picture's rate limit is doing (the per-image serial
            // makes this a no-op for a static frame): a small picture per
            // tick is what makes a 60 fps video possible.
            self.upload_video_layers(host, &video_layers);
            // The dev page draws the screen picture (the worker's frames) and
            // needs the video layers over it: the screen picture excludes
            // them, so they travel alongside it.
            if let Some(f) = &self.live_frames {
                if f.is_watched() {
                    let overlays = video_layers
                        .iter()
                        .filter(|l| l.alpha > 0.0)
                        .map(|l| {
                            let (x, y, w, h) = video_rect(l);
                            shrike_core::phone::LiveOverlay {
                                id: l.image_id,
                                serial: l.serial,
                                pw: l.width,
                                ph: l.height,
                                x,
                                y,
                                w,
                                h,
                                rgba: l.rgba.clone(),
                            }
                        })
                        .collect();
                    f.publish_overlays(overlays);
                }
            }
            picture = self.draw_current(host, now, cmds.len());
        }
        let drawn = match picture {
            Some(stats) => stats,
            None => {
                // Fallback: the UI kit atlas, one script sprite per piece.
                if self.atlas.is_none() && now >= self.atlas_next {
                    self.atlas_next = now + 0.5;
                    match gameui().map(|ui| ui.game_atlas()) {
                        Some(AtlasPoll::Ready(atlas)) => {
                            host.log(
                                VISE_LOG_INFO,
                                &format!(
                                    "phone display: UI kit atlas ready ({}x{}, {} font(s), {} shape(s))",
                                    atlas.width,
                                    atlas.height,
                                    atlas.fonts.len(),
                                    atlas.shapes.len()
                                ),
                            );
                            self.atlas = Some(*atlas);
                        }
                        Some(AtlasPoll::Failed(why)) | Some(AtlasPoll::Unsupported(why)) => {
                            if !self.atlas_logged {
                                self.atlas_logged = true;
                                host.log(
                                    VISE_LOG_INFO,
                                    &format!("phone display: no UI kit atlas yet ({why})"),
                                );
                            }
                        }
                        _ => {}
                    }
                }
                if self.atlas.is_none() {
                    return false;
                }
                if !self.ensure(host, now) {
                    return false;
                }
                let Some(atlas) = self.atlas.as_ref() else {
                    return false;
                };
                draw(host, atlas, self.rt, &cmds)
            }
        };
        self.stats = drawn;
        if drawn.dropped > 0 && self.last_dropped == 0 {
            host.log(
                VISE_LOG_INFO,
                &format!(
                    "phone display: {} sprite(s) drawn, {} dropped (limit {SPRITE_BUDGET})",
                    drawn.sprites, drawn.dropped
                ),
            );
        }
        self.last_dropped = drawn.dropped;
        // VISE's own script-sprite counter (ABI 1.11): how close this frame is
        // to the game's 400 and how many of them are not ours. Only the atlas
        // path draws many sprites.
        if picture.is_none() {
            if let Some(b) = gameui().and_then(|ui| ui.sprite_budget()) {
                if b.current >= b.warn_at && !self.told_sprites {
                    self.told_sprites = true;
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone display: script sprites {}/{} this frame (warn {}): ours {}, other scripts {}, other sprite calls {}",
                            b.current,
                            b.cap,
                            b.warn_at,
                            drawn.sprites,
                            b.current.saturating_sub(drawn.sprites),
                            b.other
                        ),
                    );
                }
            }
        }
        if !self.bound {
            self.warm += 1;
            if self.warm >= WARM_FRAMES {
                self.bind(host, now);
            }
        }
        // How often the screen image is sent: a static screen uploads once,
        // an animated one once per changed frame.
        if now - self.uploads_at >= UPLOAD_LOG_S {
            if self.uploads > 0 {
                host.log(
                    VISE_LOG_INFO,
                    &format!(
                        "phone display: {} screen upload(s) by the tick, {} frame(s) by the raster worker in the last {:.0} s",
                        self.uploads, self.worker_frames, UPLOAD_LOG_S
                    ),
                );
            }
            if self.video_uploads > 0 {
                host.log(
                    VISE_LOG_INFO,
                    &format!(
                        "phone display: {} video picture upload(s) in the last {:.0} s (last serial {})",
                        self.video_uploads, UPLOAD_LOG_S, self.video_last_serial
                    ),
                );
            }
            self.video_uploads = 0;
            self.uploads = 0;
            self.worker_frames = 0;
            self.uploads_at = now;
        }
        self.on_glass = true;
        true
    }
}

impl PhoneDisplay {
    /// Free the target and give the phone its old one back.
    pub fn detach(&mut self, host: &ViseHost, now: f64) {
        if self.bound && !self.ent.is_null() {
            let exists = native::call(
                host,
                native::DOES_ENTITY_EXIST,
                NativeCall::new().handle(self.ent),
            )
            .map(|r| r.bool())
            .unwrap_or(false);
            if exists {
                // The 3D phone screen comes back now, but the game's own
                // target still holds a stale native frame (the lock screen):
                // cover it with our last 2D frame first — both on the target
                // the entity is on and on the one being handed back.
                let current = native::call(
                    host,
                    native::GET_ENTITY_RENDER_TARGET_ID,
                    NativeCall::new().handle(self.ent).i32(0),
                )
                .map(|r| r.i32())
                .unwrap_or(-1);
                if current > 0 && current != self.rt {
                    self.paint_cover(host, current);
                }
                if self.was > 0 && self.was != current {
                    self.paint_cover(host, self.was);
                }
                let back = if self.was > 0 { self.was } else { 0 };
                let _ = native::call(
                    host,
                    native::UPDATE_RENDER_TARGET_ON_ENTITY,
                    NativeCall::new().handle(self.ent).i32(0).i32(back),
                );
            }
            host.log(VISE_LOG_INFO, "phone display: screen closed, phone target restored");
        }
        if self.rt >= 0 {
            // The target stays allocated for the session: allocating and
            // freeing a 690x1206 target on every app switch is exactly the
            // churn the game does not survive under frame generation. One
            // target lives as long as the plugin does.
        }
        let _ = now;
        self.fails = 0;
        // The next screen is rasterized again, even if it looks the same.
        self.frame_hash = u64::MAX;
        self.fresh = true;
        self.picture_failed = false;
        self.over_budget_run = 0;
        self.told_budget = false;
        self.ent = Handle::default();
        self.bound = false;
        self.was = -1;
        self.warm = 0;
        self.stats = GlassStats::default();
    }

    /// Make sure a target exists and the phone entity is known; returns false
    /// when the phone in the hand cannot be found or the target cannot be
    /// allocated (a few tries, then give up for the session).
    fn ensure(&mut self, host: &ViseHost, _now: f64) -> bool {
        if self.rt >= 0 && !self.ent.is_null() {
            if self.bound {
                // The phone object outlives the screen and the game keeps
                // re-binding its own phone screen target to it (every time the
                // home redraws, about once a second): check every tick and put
                // ours back at once, so the game's screen shows for at most one
                // frame.
                if let Some(r) = native::call(
                    host,
                    native::GET_ENTITY_RENDER_TARGET_ID,
                    NativeCall::new().handle(self.ent).i32(0),
                ) {
                    let current = r.i32();
                    if current != self.rt {
                        if current > 0 {
                            // The game just put its native frame (the lock
                            // screen) on the glass: cover it with our 2D
                            // frame before handing the glass back to ours.
                            self.was = current;
                            self.paint_cover(host, current);
                        }
                        let _ = native::call(
                            host,
                            native::UPDATE_RENDER_TARGET_ON_ENTITY,
                            NativeCall::new().handle(self.ent).i32(0).i32(self.rt),
                        );
                        self.reasserts = self.reasserts.saturating_add(1);
                        if self.reasserts == 1 || self.reasserts % REASSERT_LOG_EVERY == 0 {
                            host.log(
                                VISE_LOG_INFO,
                                &format!(
                                    "phone display: the phone was on target {current}, put ours back ({} time(s) so far)",
                                    self.reasserts
                                ),
                            );
                        }
                    }
                }
            }
            return true;
        }
        // The phone prop takes a few frames to come to hand after the phone
        // opens: try for about half a second, then leave it for this opening.
        if self.fails >= 30 {
            return false;
        }
        let ent = find_phone(host);
        let Some(ent) = ent else {
            self.fails += 1;
            if self.fails == 1 {
                host.log(
                    VISE_LOG_INFO,
                    "phone display: the phone in the hand was not found (no glass screen)",
                );
            }
            return false;
        };
        if self.rt < 0 {
            let id = native::call(
                host,
                native::ALLOCATE_RENDER_TARGET,
                NativeCall::new()
                    .i32(GLASS_W as i32)
                    .i32(GLASS_H as i32)
                    .i32(28)
                    .bool(false),
            )
            .map(|r| r.i32())
            .unwrap_or(-1);
            if id < 0 {
                self.fails += 1;
                host.log(
                    VISE_LOG_INFO,
                    &format!("phone display: no render target for the phone ({id})"),
                );
                return false;
            }
            self.rt = id;
        }
        self.ent = ent;
        true
    }

    /// Bind our target to the phone entity.
    fn bind(&mut self, host: &ViseHost, now: f64) {
        let was = native::call(
            host,
            native::GET_ENTITY_RENDER_TARGET_ID,
            NativeCall::new().handle(self.ent).i32(0),
        )
        .map(|r| r.i32())
        .unwrap_or(-1);
        self.was = if was != self.rt { was } else { -1 };
        // The native frame this target holds (the lock screen at open) is
        // covered with our 2D frame before our own target takes over, so it
        // never shows through — not even for the frames before the bind.
        if self.was > 0 {
            self.paint_cover(host, self.was);
        }
        let status = native::call(
            host,
            native::UPDATE_RENDER_TARGET_ON_ENTITY,
            NativeCall::new().handle(self.ent).i32(0).i32(self.rt),
        );
        let _ = now;
        self.bound = status.is_some();
        if self.bound {
            host.log(
                VISE_LOG_INFO,
                &format!(
                    "phone display: drawing on the phone glass (render target {})",
                    self.rt
                ),
            );
        } else {
            host.log(
                VISE_LOG_INFO,
                &format!("phone display: binding render target {} failed", self.rt),
            );
        }
    }

    /// Paint the last uploaded screen picture into render target `target`
    /// (the game's own phone screen): the native 3D frame (the lock screen)
    /// is covered with our 2D content before it can show. Video layers go
    /// over it, so a lock screen under the video is covered too.
    fn paint_cover(&self, host: &ViseHost, target: i32) {
        if let Some(key) = self.picture_key {
            let mut sprites = Vec::with_capacity(1 + self.video_sprites.len());
            sprites.push((key, GLASS_PICTURE.to_string(), 0u32, 0, GLASS_W, GLASS_H));
            for (_, key, name, x, y, w, h) in &self.video_sprites {
                sprites.push((*key, name.clone(), *x, *y, *w, *h));
            }
            let _ = draw_sprites(host, target, &sprites);
        }
    }
}

/// The destination rect of a video layer as rounded glass-pixel sprite rect.
fn video_rect(layer: &raster::VideoLayer) -> (u32, u32, u32, u32) {
    let round = |v: f32| v.round().max(0.0) as u32;
    let x = round(layer.x);
    let y = round(layer.y);
    let w = round(layer.w).max(if layer.w > 0.0 { 1 } else { 0 });
    let h = round(layer.h).max(if layer.h > 0.0 { 1 } else { 0 });
    (x, y, w, h)
}

/// Jenkins One-At-A-Time (RAGE `joaat`), lower-cased first: the texture hash
/// of a picture inserted under a name.
pub fn joaat(text: &str) -> u32 {
    let mut hash: u32 = 0;
    for b in text.bytes() {
        hash = hash.wrapping_add(u32::from(b.to_ascii_lowercase()));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash = hash.wrapping_add(hash << 15);
    hash
}

mod debug;
mod draw;
mod layers;
mod painter;
mod tiles;
mod upload;
#[cfg(test)]
mod tests;

use draw::{draw_sprites, find_phone};
use painter::draw;

pub use debug::PhoneDebug;
pub use tiles::Tiles;
