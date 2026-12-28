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
//! While the screen is up the binding is checked once a second and put back if
//! the game moved the entity to another target. When the screen closes the old
//! target is restored and ours is freed (leaving a freed target bound is what
//! makes the phone show nothing afterwards).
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
/// Frames drawn into the target before it is bound to the phone.
const WARM_FRAMES: u32 = 3;
/// Script sprites a frame may use (the game's list holds 400 for every script).
pub const SPRITE_BUDGET: u32 = 360;
/// Seconds between binding re-checks while the screen is up.
const RECHECK_S: f64 = 1.0;
/// Seconds between tile registration attempts.
const TILE_RETRY_S: f64 = 2.0;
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
/// After this many frames in a row went over the raster budget the next one
/// is uploaded anyway: a slow raster is better than a screen that never moves.
const MAX_BUDGET_SKIPS: u32 = 3;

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
    /// Time of the last binding re-check.
    checked_at: f64,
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
    /// it was rasterized from.
    pixels: Vec<u8>,
    frame_hash: u64,
    /// A copy of the last uploaded screen image: a frame whose pixels are
    /// identical is not uploaded again.
    uploaded: Vec<u8>,
    /// Screen uploads since the last "N upload(s)" log line and its time.
    uploads: u32,
    uploads_at: f64,
    /// Picture key of the uploaded screen image.
    picture_key: Option<u64>,
    /// True when the host refused a screen picture: the atlas sprites remain.
    picture_failed: bool,
    told_picture: bool,
    /// Draw ops of the screen the picture log line was written for.
    told_ops: usize,
    /// A frame may take this long to rasterize; past it the previous good
    /// picture stays (tests shorten it).
    raster_budget: Duration,
    /// Frames kept back because rasterizing took longer than the budget.
    pub budget_skips: u32,
    /// Skipped frames in a row (reset when a frame goes up).
    over_budget_run: u32,
    /// Logged that a frame went over the raster budget.
    told_budget: bool,
    /// Logged that script sprites reached the warning level (atlas path).
    told_sprites: bool,
    /// Uploads the screen image (`picture_rgba` by default; tests substitute).
    picture_upload: Option<Box<dyn Fn(&[u8]) -> Option<u64>>>,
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
            checked_at: 0.0,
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
            uploads_at: 0.0,
            picture_key: None,
            picture_failed: false,
            told_picture: false,
            told_ops: 0,
            raster_budget: RASTER_BUDGET,
            budget_skips: 0,
            over_budget_run: 0,
            told_budget: false,
            told_sprites: false,
            picture_upload: None,
        }
    }

    /// True while our target is bound to the phone.
    pub fn is_on_glass(&self) -> bool {
        self.bound
    }

    /// Use `upload` instead of `picture_rgba` for the screen image (tests).
    pub fn with_picture(mut self, upload: impl Fn(&[u8]) -> Option<u64> + 'static) -> Self {
        self.picture_upload = Some(Box::new(upload));
        self
    }

    /// Use `budget` as the raster time limit (tests).
    pub fn with_raster_budget(mut self, budget: Duration) -> Self {
        self.raster_budget = budget;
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
        if !live {
            self.detach(host, now);
            self.on_glass = false;
            return false;
        }
        let (cmds, images) = {
            let f = frame.lock().unwrap_or_else(|e| e.into_inner());
            (
                f.cmds.clone(),
                if f.images.is_empty() { Vec::new() } else { f.images.clone() },
            )
        };
        if cmds.is_empty() {
            self.detach(host, now);
            self.on_glass = false;
            return false;
        }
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
        // frame on the CPU, upload it as a game picture (`picture_rgba`
        // replaces the picture of that name in place) and draw that picture
        // full screen into the phone's target.
        let mut picture: Option<GlassStats> = None;
        if !self.picture_failed {
            let hash = raster::frame_hash(&cmds);
            if hash != self.frame_hash || self.picture_key.is_none() {
                let started = Instant::now();
                raster::render_into(&cmds, &images, GLASS_W, GLASS_H, &mut self.pixels);
                let took = started.elapsed();
                // Over the raster budget: keep the previous good picture and
                // leave the hash alone so the frame is tried again next tick.
                // A run of skipped frames ends: a screen that never moves is
                // worse than one slow frame.
                let over = took > self.raster_budget && self.picture_key.is_some();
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
                    // The same image as the last upload: nothing to send. A
                    // draw list can change without the picture changing, and
                    // a screen that does not move is never uploaded again.
                    if self.picture_key.is_some() && self.pixels == self.uploaded {
                        self.told_budget = false;
                        self.over_budget_run = 0;
                    } else {
                        let uploaded = match &self.picture_upload {
                            Some(upload) => upload(&self.pixels),
                            None => gameui().and_then(|ui| {
                                ui.picture_rgba(GLASS_PICTURE, GLASS_W, GLASS_H, &self.pixels)
                            }),
                        };
                        match uploaded {
                            Some(key) => {
                                self.picture_key = Some(key);
                                self.uploaded.clear();
                                self.uploaded.extend_from_slice(&self.pixels);
                                self.uploads = self.uploads.saturating_add(1);
                                self.told_budget = false;
                                self.over_budget_run = 0;
                            }
                            None => {
                                self.picture_failed = true;
                                if !self.told_picture {
                                    self.told_picture = true;
                                    host.log(
                                        VISE_LOG_INFO,
                                        "phone display: the host refused the screen picture (picture_rgba): using the UI kit atlas sprites instead",
                                    );
                                }
                            }
                        }
                    }
                }
            }
            if let Some(key) = self.picture_key {
                if self.told_ops != cmds.len() {
                    self.told_ops = cmds.len();
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone display: screen picture {GLASS_W}x{GLASS_H}: {} draw op(s) as one sprite (sprite budget {SPRITE_BUDGET})",
                            cmds.len()
                        ),
                    );
                }
                if self.ensure(host, now) {
                    picture = Some(draw_picture(host, self.rt, key));
                }
            }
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
                        "phone display: {} screen upload(s) in the last {:.0} s",
                        self.uploads, UPLOAD_LOG_S
                    ),
                );
            }
            self.uploads = 0;
            self.uploads_at = now;
        }
        self.on_glass = true;
        true
    }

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
            let _ = native::call(
                host,
                native::DEALLOCATE_RENDER_TARGET,
                NativeCall::new().i32(self.rt),
            );
        }
        if self.bound {
            self.checked_at = now;
        }
        self.rt = -1;
        self.fails = 0;
        // The next screen is rasterized again, even if it looks the same.
        self.frame_hash = u64::MAX;
        self.picture_failed = false;
        self.ent = Handle::default();
        self.bound = false;
        self.was = -1;
        self.warm = 0;
        self.stats = GlassStats::default();
    }

    /// Make sure a target exists and the phone entity is known; returns false
    /// when the phone in the hand cannot be found or the target cannot be
    /// allocated (a few tries, then give up for the session).
    fn ensure(&mut self, host: &ViseHost, now: f64) -> bool {
        if self.rt >= 0 && !self.ent.is_null() {
            if self.bound && now - self.checked_at >= RECHECK_S {
                // The phone object outlives the screen: closing and opening
                // the phone again can leave the entity on another target while
                // our state still says "bound". Check and put ours back.
                self.checked_at = now;
                if let Some(r) = native::call(
                    host,
                    native::GET_ENTITY_RENDER_TARGET_ID,
                    NativeCall::new().handle(self.ent).i32(0),
                ) {
                    let current = r.i32();
                    if current != self.rt {
                        if current > 0 {
                            self.was = current;
                        }
                        let _ = native::call(
                            host,
                            native::UPDATE_RENDER_TARGET_ON_ENTITY,
                            NativeCall::new().handle(self.ent).i32(0).i32(self.rt),
                        );
                        host.log(
                            VISE_LOG_INFO,
                            &format!("phone display: the phone was on target {current}, put ours back"),
                        );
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
        let status = native::call(
            host,
            native::UPDATE_RENDER_TARGET_ON_ENTITY,
            NativeCall::new().handle(self.ent).i32(0).i32(self.rt),
        );
        self.checked_at = now;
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

/// Draw the uploaded screen picture full screen into the target: one sprite.
fn draw_picture(host: &ViseHost, rt: i32, key: u64) -> GlassStats {
    let _ = native::call(
        host,
        native::SET_SCRIPT_GFX_DRAW_ORDER,
        NativeCall::new().i32(DRAW_ORDER),
    );
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(rt));
    let call = NativeCall::new()
        .u64(key)
        .i32(joaat(GLASS_PICTURE) as i32)
        .f32(0.5)
        .f32(0.5)
        .f32(1.0)
        .f32(1.0)
        .f32(0.0)
        .i32(255)
        .i32(255)
        .i32(255)
        .i32(255)
        .f32(0.0)
        .f32(0.0)
        .f32(1.0)
        .f32(1.0);
    let ok = native::call(host, native::DRAW_SCRIPT_SPRITE_WITH_UV, call).is_some();
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(0));
    GlassStats {
        sprites: u32::from(ok),
        dropped: 0,
    }
}

/// The entity in the player's hands whose model is the ped's phone model.
fn find_phone(host: &ViseHost) -> Option<Handle> {
    let ped = native::call(host, native::PLAYER_PED_ID, NativeCall::new())?.handle();
    if ped.is_null() {
        return None;
    }
    let model = native::call(
        host,
        native::GET_MOBILE_PHONE_MODEL_FOR_PED,
        NativeCall::new().handle(ped),
    )?
    .u64();
    if model == 0 {
        return None;
    }
    for hash in [
        native::GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND,
        native::GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND,
    ] {
        let Some(e) = native::call(host, hash, NativeCall::new().handle(ped)).map(|r| r.handle())
        else {
            continue;
        };
        if e.is_null() {
            continue;
        }
        if let Some(m) = native::call(host, native::GET_ENTITY_MODEL, NativeCall::new().handle(e))
        {
            if m.u64() == model {
                return Some(e);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Draw `cmds` into render target `rt` and restore the default one.
fn draw(host: &ViseHost, atlas: &GameAtlas, rt: i32, cmds: &[DrawCmd]) -> GlassStats {
    if rt < 0 {
        return GlassStats::default();
    }
    let _ = native::call(
        host,
        native::SET_SCRIPT_GFX_DRAW_ORDER,
        NativeCall::new().i32(DRAW_ORDER),
    );
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(rt));
    let mut painter = Painter {
        host,
        atlas,
        count: 0,
        dropped: 0,
        clip: None,
    };
    for cmd in cmds {
        match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => painter.rect(*x, *y, *w, *h, *color, *rounding),
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                color,
                rounding,
                thickness,
            } => painter.outline(*x, *y, *w, *h, *color, *rounding, *thickness),
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => painter.line(*x1, *y1, *x2, *y2, *color, *thickness),
            DrawCmd::GradientRect {
                x,
                y,
                w,
                h,
                from,
                direction,
                ..
            } => {
                // No gradient in the sprite path: the top/left colour fills it.
                let _ = direction;
                painter.rect(*x, *y, *w, *h, *from, 0.0);
            }
            DrawCmd::Text {
                x,
                y,
                text,
                size_px,
                color,
                align,
                weight,
                max_width,
            } => painter.text(*x, *y, text, *size_px, *color, *align, *weight, *max_width),
            DrawCmd::PushClip { x, y, w, h } => painter.push_clip(*x, *y, *w, *h),
            DrawCmd::PopClip => painter.clip = None,
            // Pixel canvases are an overlay feature (uploaded RGBA8); the
            // sprite path has no canvas.
            DrawCmd::Image { .. } => {}
        }
    }
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(0));
    GlassStats {
        sprites: painter.count,
        dropped: painter.dropped,
    }
}

#[derive(Clone, Copy)]
struct Clip {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Painter<'a> {
    host: &'a ViseHost,
    atlas: &'a GameAtlas,
    count: u32,
    dropped: u32,
    clip: Option<Clip>,
}

fn rgba(color: Color) -> [i32; 4] {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as i32;
    [c(color.r), c(color.g), c(color.b), c(color.a)]
}

impl<'a> Painter<'a> {
    /// One script sprite: `(u1, v1, u2, v2)` in atlas fractions.
    #[allow(clippy::too_many_arguments)]
    fn sprite(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, uv: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 || !x.is_finite() || !y.is_finite() {
            return;
        }
        let [r, g, b, a] = rgba(color);
        if a <= 0 {
            return;
        }
        // Clip: shrink the piece to the intersection and move its UVs with it.
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        let [mut u1, mut v1, mut u2, mut v2] = uv;
        if let Some(c) = self.clip {
            if x >= c.x + c.w || y >= c.y + c.h || x + w <= c.x || y + h <= c.y {
                return;
            }
            if x < c.x {
                u1 += (u2 - u1) * (c.x - x) / w;
                w -= c.x - x;
                x = c.x;
            }
            if y < c.y {
                v1 += (v2 - v1) * (c.y - y) / h;
                h -= c.y - y;
                y = c.y;
            }
            if x + w > c.x + c.w {
                u2 -= (u2 - u1) * (x + w - c.x - c.w) / w;
                w = c.x + c.w - x;
            }
            if y + h > c.y + c.h {
                v2 -= (v2 - v1) * (y + h - c.y - c.h) / h;
                h = c.y + c.h - y;
            }
        }
        if self.count >= SPRITE_BUDGET {
            self.dropped += 1;
            return;
        }
        let sw = GLASS_W as f32;
        let sh = GLASS_H as f32;
        let call = NativeCall::new()
            .u64(self.atlas.key)
            .i32(self.atlas.texture_hash as i32)
            .f32((x + w * 0.5) / sw)
            .f32((y + h * 0.5) / sh)
            .f32(w / sw)
            .f32(h / sh)
            .f32(0.0)
            .i32(r)
            .i32(g)
            .i32(b)
            .i32(a)
            .f32(u1)
            .f32(v1)
            .f32(u2)
            .f32(v2);
        if native::call(self.host, native::DRAW_SCRIPT_SPRITE_WITH_UV, call).is_some() {
            self.count += 1;
        }
    }

    /// UV of an atlas rectangle.
    fn uv(&self, r: &super::gameui::AtlasRect) -> [f32; 4] {
        let aw = self.atlas.width.max(1) as f32;
        let ah = self.atlas.height.max(1) as f32;
        [
            r.x as f32 / aw,
            r.y as f32 / ah,
            (r.x as f32 + r.w as f32) / aw,
            (r.y as f32 + r.h as f32) / ah,
        ]
    }

    fn white_uv(&self) -> [f32; 4] {
        match self.atlas.shapes.iter().find(|(n, _)| n == "white") {
            Some((_, r)) => {
                // Inset one pixel so filtering never picks up a neighbour.
                let aw = self.atlas.width.max(1) as f32;
                let ah = self.atlas.height.max(1) as f32;
                [
                    (r.x as f32 + 1.0) / aw,
                    (r.y as f32 + 1.0) / ah,
                    (r.x as f32 + r.w as f32 - 1.0) / aw,
                    (r.y as f32 + r.h as f32 - 1.0) / ah,
                ]
            }
            None => [0.0, 0.0, 1.0, 1.0],
        }
    }

    /// A plain (square) rectangle piece.
    fn block(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let uv = self.white_uv();
        self.sprite(x, y, w, h, color, uv);
    }

    /// A filled rectangle; `rounding` is drawn as four corner discs and two
    /// crossing rectangles (six sprites) when the atlas has a "circle" shape.
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, rounding: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = rounding.min(w * 0.5).min(h * 0.5);
        let circle = self
            .atlas
            .shapes
            .iter()
            .find(|(n, _)| n == "circle")
            .map(|(_, r)| *r);
        match circle {
            Some(c) if r >= 1.0 => {
                let uv = self.uv(&c);
                let d = r * 2.0;
                self.block(x + r, y, w - d, h, color);
                self.block(x, y + r, w, h - d, color);
                self.sprite(x, y, d, d, color, uv);
                self.sprite(x + w - d, y, d, d, color, uv);
                self.sprite(x, y + h - d, d, d, color, uv);
                self.sprite(x + w - d, y + h - d, d, d, color, uv);
            }
            _ => self.block(x, y, w, h, color),
        }
    }

    fn outline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Color,
        rounding: f32,
        thickness: f32,
    ) {
        let t = thickness.max(1.0);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let _ = rounding;
        // Four thin rectangles; they overlap at the corners, which is invisible
        // for an opaque colour and fine for a translucent one.
        self.block(x, y, w, t, color);
        self.block(x, y + h - t, w, t, color);
        self.block(x, y + t, t, h - 2.0 * t, color);
        self.block(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, thickness: f32) {
        let t = thickness.max(1.0);
        if (y1 - y2).abs() < 0.5 {
            self.block(x1.min(x2), y1 - t * 0.5, (x2 - x1).abs(), t, color);
        } else if (x1 - x2).abs() < 0.5 {
            self.block(x1 - t * 0.5, y1.min(y2), t, (y2 - y1).abs(), color);
        }
    }

    fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let next = Clip { x, y, w, h };
        self.clip = Some(match self.clip {
            Some(c) => {
                let x0 = c.x.max(next.x);
                let y0 = c.y.max(next.y);
                let x1 = (c.x + c.w).min(next.x + next.w);
                let y1 = (c.y + c.h).min(next.y + next.h);
                Clip {
                    x: x0,
                    y: y0,
                    w: (x1 - x0).max(0.0),
                    h: (y1 - y0).max(0.0),
                }
            }
            None => next,
        });
    }

    /// The atlas face for a text weight.
    fn face(&self, weight: i32) -> Option<&super::gameui::AtlasFont> {
        let name = match weight {
            WEIGHT_SEMIBOLD => "bold",
            WEIGHT_BOLD => "condensed",
            _ => "plain",
        };
        self.atlas.fonts.iter().find(|f| f.face == name)
    }

    /// Draw one line of text: `x` is the left edge (or the centre / right edge
    /// with `align`), `y` the top of the line, as in `vise_draw_api_v1`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        size_px: f32,
        color: Color,
        align: i32,
        weight: i32,
        max_width: f32,
    ) {
        if text.is_empty() || !size_px.is_finite() || size_px <= 0.0 {
            return;
        }
        // Copied out of the atlas: `sprite` needs `&mut self` while we read
        // the glyph table.
        let Some(font) = self.face(weight).cloned() else {
            return;
        };
        let scale = size_px / font.size.max(1) as f32;
        let advance_of = |code: u32| -> f32 {
            match font.glyphs.binary_search_by_key(&code, |g| g.code) {
                Ok(i) => font.glyphs[i].advance as f32 * scale,
                Err(_) => 0.0,
            }
        };
        // Cut the text to max_width with a trailing ellipsis when asked.
        let mut shown: Vec<char> = text.chars().collect();
        if max_width > 0.0 {
            let width = |cs: &[char]| cs.iter().map(|c| advance_of(*c as u32)).sum::<f32>();
            if width(&shown) > max_width {
                let ell = advance_of('…' as u32);
                let mut keep = 0usize;
                let mut acc = 0.0f32;
                for (i, c) in shown.iter().enumerate() {
                    let a = advance_of(*c as u32);
                    if acc + a + ell > max_width {
                        break;
                    }
                    acc += a;
                    keep = i + 1;
                }
                shown.truncate(keep);
                shown.push('…');
            }
        }
        let width: f32 = shown.iter().map(|c| advance_of(*c as u32)).sum();
        let mut pen = if align == ALIGN_CENTER {
            x - width * 0.5
        } else if align == ALIGN_RIGHT {
            x - width
        } else {
            x
        };
        let pad = font.pad as f32 * scale;
        for ch in shown {
            let code = ch as u32;
            let Ok(i) = font.glyphs.binary_search_by_key(&code, |g| g.code) else {
                continue;
            };
            let g = font.glyphs[i];
            if ch != ' ' {
                let aw = self.atlas.width.max(1) as f32;
                let ah = self.atlas.height.max(1) as f32;
                let uv = [
                    g.x as f32 / aw,
                    g.y as f32 / ah,
                    (g.x as f32 + g.w as f32) / aw,
                    (g.y as f32 + g.h as f32) / ah,
                ];
                self.sprite(
                    pen + g.xoff as f32 * scale,
                    y - pad,
                    g.w as f32 * scale,
                    g.h as f32 * scale,
                    color,
                    uv,
                );
            }
            pen += g.advance as f32 * scale;
        }
    }
}

/// Tile bookkeeping for the phone home grid: registration and launches.
///
/// Extensions ask for a tile by name (`shrike.phone.app`); the host's
/// `phone_app_add` may refuse until the phone home is up, so the request is
/// retried every couple of seconds. `phone_app_poll` counts launches; a poll
/// that fails means the tile was lost (the home was rebuilt), so the tile is
/// registered again.
pub struct Tiles {
    started: std::time::Instant,
    entries: Vec<TileEntry>,
    /// The picture key of the generated tile icon (one per session).
    icon: Option<u64>,
}

struct TileEntry {
    name: String,
    label: String,
    id: Option<u32>,
    retry_at: f64,
    /// Launches seen but not yet taken by the caller.
    taps: u32,
    /// Logged once when the tile could not be added.
    told: bool,
}

impl Tiles {
    pub fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            entries: Vec::new(),
            icon: None,
        }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Ask for a tile; `name` is the host-side id (letters, digits, `_`).
    pub fn add(&mut self, name: &str, label: &str) {
        if self.entries.iter().any(|e| e.name == name) {
            return;
        }
        self.entries.push(TileEntry {
            name: name.to_string(),
            label: label.to_string(),
            id: None,
            retry_at: 0.0,
            taps: 0,
            told: false,
        });
    }

    /// True once the tile of `name` is registered with the host.
    pub fn is_registered(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.name == name && e.id.is_some())
    }

    /// Register missing tiles and poll the registered ones; returns how many
    /// launches happened since the last call for the tile `name`.
    pub fn poll(&mut self, host: &ViseHost, name: &str) -> u32 {
        let now = self.now();
        let Some(i) = self.entries.iter().position(|e| e.name == name) else {
            return 0;
        };
        if self.entries[i].id.is_none() && now >= self.entries[i].retry_at {
            self.entries[i].retry_at = now + TILE_RETRY_S;
            let added = gameui().and_then(|ui| {
                let key = match self.icon {
                    Some(key) => key,
                    None => {
                        let key = ui.picture_rgba(
                            "shrike_tile_icon",
                            64,
                            64,
                            &super::gameui::generated_icon(),
                        )?;
                        self.icon = Some(key);
                        key
                    }
                };
                ui.phone_app_add(&self.entries[i].name, &self.entries[i].label, key)
            });
            match added {
                Some(id) => {
                    self.entries[i].id = Some(id);
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone tile added: {} (id 0x{id:08X})",
                            self.entries[i].label
                        ),
                    );
                }
                None => {
                    if !self.entries[i].told {
                        self.entries[i].told = true;
                        host.log(
                            VISE_LOG_INFO,
                            &format!("phone tile not added yet: {}", self.entries[i].label),
                        );
                    }
                }
            }
        }
        let entry = &mut self.entries[i];
        let Some(id) = entry.id else {
            return 0;
        };
        match gameui().and_then(|ui| ui.phone_app_poll(id)) {
            Some(opened) => {
                let total = entry.taps + opened;
                entry.taps = 0;
                total
            }
            None => {
                entry.id = None;
                entry.retry_at = now + TILE_RETRY_S;
                entry.told = false;
                0
            }
        }
    }
}

impl Default for Tiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tiles {
    /// (host-side name, tile id) of every tile the host accepted.
    pub fn ids(&self) -> Vec<(String, u32)> {
        self.entries
            .iter()
            .filter_map(|e| e.id.map(|id| (e.name.clone(), id)))
            .collect()
    }
}

/// Logs the game phone's focus state when it changes: which tile the home has
/// focused and whether VISE treats it as one of our apps (`kind=1`) or as a
/// stock tile (`kind=3`), so a label or a launch that never arrives can be
/// traced from `vise.log`.
#[derive(Default)]
pub struct PhoneDebug {
    last: String,
    next_at: f64,
}

impl PhoneDebug {
    pub fn tick(&mut self, host: &ViseHost, now: f64) {
        if now < self.next_at {
            return;
        }
        self.next_at = now + 0.25;
        let Some(ui) = gameui() else { return };
        let Some(st) = ui.phone_screen_state() else { return };
        let mut line = format!("home={} kind={}", st.home_active, st.focused_app_kind);
        if st.home_active != 0 {
            line.push_str(&format!(
                " focused=0x{:08X} tile=0x{:08X} slot={} fill={} clear={} change={}",
                st.focused_app_id,
                st.focused_tile_id,
                st.focused_slot,
                st.home_fill_generation,
                st.home_clear_generation,
                st.home_change_generation
            ));
            match ui.phone_selected_app() {
                Some(app) => {
                    let name = unsafe { std::ffi::CStr::from_ptr(app.display_name.as_ptr()) }
                        .to_string_lossy();
                    line.push_str(&format!(
                        " selected=0x{:08X} label=0x{:08X} name={:?}",
                        app.id, app.label_hash, name
                    ));
                }
                None => line.push_str(" selected=none"),
            }
            if let Some(grid) = ui.phone_grid_snapshot() {
                let count = (grid.count as usize).min(grid.tiles.len());
                line.push_str(&format!(" grid={} at={}", grid.count, grid.focused_index));
                for (name, id) in super::host::tile_ids() {
                    let at = grid.tiles[..count].iter().position(|t| t.app_id == id);
                    let at = match at {
                        Some(slot) => slot.to_string(),
                        None => "missing".to_string(),
                    };
                    line.push_str(&format!(" {name}@{at}"));
                }
            }
            if let Some(b) = ui.sprite_budget() {
                line.push_str(&format!(" sprites={}/{}", b.current, b.cap));
            }
        }
        if line != self.last {
            self.last = line.clone();
            host.log(VISE_LOG_INFO, &format!("phone debug: {line}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::vise::abi::ViseStrView;
    use crate::bridge::vise::gameui::{AtlasFont, AtlasGlyph, AtlasRect};
    use crate::bridge::vise::ViseNativeCtxV1;
    use crate::bridge::vise::host::{VISE_OK, ViseHostApiV1};
    use shrike_core::ui::{ALIGN_CENTER, Color, WEIGHT_REGULAR, shared};
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static CALLS: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());
    /// The two tests share the fakes: run them one at a time.
    static TESTS: Mutex<()> = Mutex::new(());
    /// The target the phone entity is on.
    static RT: AtomicU32 = AtomicU32::new(9);

    unsafe extern "C" fn fake_query(_c: *mut c_void, name: ViseStrView, out: *mut i32) -> i32 {
        let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
        unsafe { *out = i32::from(n == b"natives") };
        VISE_OK
    }

    unsafe extern "C" fn fake_invoke(_c: *mut c_void, hash: u64, ctx: *mut ViseNativeCtxV1) -> i32 {
        let c = unsafe { &mut *ctx };
        let args = c.args[..c.arg_count as usize].to_vec();
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).push((hash, args.clone()));
        match hash {
            native::PLAYER_PED_ID => c.returns[0] = 0x10,
            native::GET_MOBILE_PHONE_MODEL_FOR_PED => c.returns[0] = 0xABC,
            native::GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND => c.returns[0] = 0x20,
            native::GET_ENTITY_MODEL => c.returns[0] = 0xABC,
            native::DOES_ENTITY_EXIST => c.returns[0] = 1,
            native::ALLOCATE_RENDER_TARGET => c.returns[0] = 5,
            native::GET_ENTITY_RENDER_TARGET_ID => c.returns[0] = RT.load(Ordering::SeqCst) as u64,
            native::UPDATE_RENDER_TARGET_ON_ENTITY => {
                RT.store(args[3] as u32, Ordering::SeqCst);
                c.returns[0] = 1;
            }
            _ => {}
        }
        VISE_OK
    }

    fn host() -> ViseHostApiV1 {
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        RT.store(9, Ordering::SeqCst);
        ViseHostApiV1 {
            size: std::mem::size_of::<ViseHostApiV1>() as u32,
            abi_major: 1,
            abi_minor: 4,
            query_capability: Some(fake_query),
            invoke_native: Some(fake_invoke),
            ..Default::default()
        }
    }

    fn atlas() -> GameAtlas {
        GameAtlas {
            key: 0x1234,
            texture_hash: 0x5678,
            width: 512,
            height: 512,
            fonts: vec![AtlasFont {
                face: "plain".into(),
                size: 30,
                line: 36,
                ascent: 28,
                descent: 8,
                pad: 4,
                cap_top: 6,
                cap: 22,
                // Sorted by code, like the host's table (binary search).
                glyphs: vec![
                    AtlasGlyph { code: 32, x: 0, y: 0, w: 0, h: 0, xoff: 0, advance: 6 },
                    AtlasGlyph { code: 65, x: 10, y: 20, w: 12, h: 20, xoff: 1, advance: 14 },
                ],
            }],
            shapes: vec![
                ("white".into(), AtlasRect { x: 0, y: 0, w: 8, h: 8 }),
                ("circle".into(), AtlasRect { x: 100, y: 0, w: 64, h: 64 }),
            ],
            icons: Vec::new(),
        }
    }

    fn white() -> Color {
        Color::rgba(1.0, 0.5, 0.25, 1.0)
    }

    fn f(args: &[u64], i: usize) -> f32 {
        f32::from_bits(args[i] as u32)
    }

    fn sprites() -> Vec<Vec<u64>> {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        calls
            .iter()
            .filter(|(h, _)| *h == native::DRAW_SCRIPT_SPRITE_WITH_UV)
            .map(|(_, a)| a.clone())
            .collect()
    }

    #[test]
    fn a_rect_and_text_become_script_sprites_in_display_pixels() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let cmds = vec![
            DrawCmd::Rect { x: 10.0, y: 20.0, w: 100.0, h: 50.0, color: white(), rounding: 0.0 },
            DrawCmd::Text {
                x: 50.0,
                y: 100.0,
                text: "A A".into(),
                size_px: 30.0,
                color: white(),
                align: ALIGN_CENTER,
                weight: WEIGHT_REGULAR,
                max_width: 0.0,
            },
            DrawCmd::Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0, color: white(), rounding: 12.0 },
        ];
        let stats = draw(&vh, &atlas(), 7, &cmds);
        assert_eq!(stats, GlassStats { sprites: 9, dropped: 0 });

        {
            let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(calls[0].0, native::SET_SCRIPT_GFX_DRAW_ORDER);
            assert_eq!(calls[0].1, vec![4]);
            assert_eq!(calls[1].0, native::SET_TEXT_RENDER_ID);
            assert_eq!(calls[1].1, vec![7]);
            assert_eq!(calls.last().unwrap().0, native::SET_TEXT_RENDER_ID);
            assert_eq!(calls.last().unwrap().1, vec![0]);
        }
        let s = sprites();
        assert_eq!(s.len(), 9);
        // The plain rectangle: centred, normalised, white shape inset one pixel.
        let r = &s[0];
        assert_eq!(r[0], 0x1234);
        assert_eq!(r[1], 0x5678);
        assert!((f(r, 2) - 60.0 / 690.0).abs() < 1e-6);
        assert!((f(r, 3) - 45.0 / 1206.0).abs() < 1e-6);
        assert!((f(r, 4) - 100.0 / 690.0).abs() < 1e-6);
        assert!((f(r, 5) - 50.0 / 1206.0).abs() < 1e-6);
        assert_eq!(r[6], 0);
        assert_eq!(&r[7..11], &[255, 128, 64, 255]);
        assert!((f(r, 11) - 1.0 / 512.0).abs() < 1e-6);
        assert!((f(r, 14) - 7.0 / 512.0).abs() < 1e-6);

        // The text: "A A" is 14 + 6 + 14 px wide, centred on x = 50.
        let g1 = &s[1];
        assert!((f(g1, 2) - 40.0 / 690.0).abs() < 1e-6, "first glyph centre");
        assert!((f(g1, 3) - 106.0 / 1206.0).abs() < 1e-6, "first glyph y (line top - pad)");
        assert!((f(g1, 4) - 12.0 / 690.0).abs() < 1e-6);
        assert!((f(g1, 5) - 20.0 / 1206.0).abs() < 1e-6);
        assert!((f(g1, 11) - 10.0 / 512.0).abs() < 1e-6);
        assert!((f(g1, 12) - 20.0 / 512.0).abs() < 1e-6);
        let g2 = &s[2];
        assert!((f(g2, 2) - 60.0 / 690.0).abs() < 1e-6, "second glyph after the space");
        // A rounded rectangle is six sprites: two crossing blocks and four discs.
        assert!((f(&s[3], 4) - 76.0 / 690.0).abs() < 1e-6, "centre block: width - 2 r");
        assert!((f(&s[3], 5) - 50.0 / 1206.0).abs() < 1e-6, "centre block: full height");
    }

    #[test]
    fn a_screen_worth_more_than_the_sprite_budget_is_still_one_sprite() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        // 12 x 16 rounded tiles with a three-digit number each: 192 x (6 + 3)
        // = 1728 sprites in the atlas path with a font, 4.8 x the budget.
        let glass = shared();
        let mut cmds = Vec::new();
        for i in 0..192 {
            let (x, y) = ((i % 12) as f32 * 53.0 + 24.0, (i / 12) as f32 * 61.0 + 196.0);
            cmds.push(DrawCmd::Rect { x, y, w: 44.0, h: 52.0, color: white(), rounding: 10.0 });
            cmds.push(DrawCmd::Text {
                x: x + 22.0,
                y: y + 12.0,
                text: format!("{:03}", i + 1),
                size_px: 22.0,
                color: white(),
                align: ALIGN_CENTER,
                weight: WEIGHT_BOLD,
                max_width: 0.0,
            });
        }
        let fallback = draw(&vh, &atlas(), 7, &cmds);
        assert_eq!(fallback.sprites, SPRITE_BUDGET, "the atlas path stops at the budget");
        // (The fake atlas has no digit glyphs: the 1152 tile sprites alone.)
        assert_eq!(fallback.dropped, 192 * 6 - SPRITE_BUDGET, "the atlas path drops the rest");

        CALLS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut d = PhoneDisplay::new().with_picture(|pixels: &[u8]| {
            assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
            Some(0x7777)
        });
        glass.lock().unwrap().cmds = cmds;
        for _ in 0..3 {
            assert!(d.tick(&vh, 1.0, true, &glass));
        }
        assert_eq!(d.stats, GlassStats { sprites: 1, dropped: 0 }, "all of it is one sprite");
        assert_eq!(sprites().len(), 3, "one sprite per frame");
    }

    #[test]
    fn a_frame_over_the_raster_budget_keeps_the_previous_picture() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let uploads = std::sync::Arc::new(AtomicU32::new(0));
        let seen = uploads.clone();
        let mut d = PhoneDisplay::new()
            .with_picture(move |_: &[u8]| {
                seen.fetch_add(1, Ordering::SeqCst);
                Some(0x7777)
            })
            .with_raster_budget(Duration::ZERO);
        let glass = shared();
        glass
            .lock()
            .unwrap()
            .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "the first frame goes up");
        assert_eq!(d.budget_skips, 0);
        // Two more warm-up frames (the same picture, one sprite each): bound.
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert!(d.is_on_glass());

        // A new frame whose raster takes longer than the (zero) budget keeps
        // the previous picture and is tried again next tick.
        glass
            .lock()
            .unwrap()
            .rect(10.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "nothing uploaded over budget");
        assert_eq!(d.budget_skips, 1);
        assert!(d.is_on_glass(), "the previous picture stays on the glass");
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(d.budget_skips, 2, "the skipped frame is retried");

        // With room in the budget the frame goes up.
        d.set_raster_budget(Duration::from_secs(60));
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 2);
        assert_eq!(d.budget_skips, 2, "no more skips");
    }

    #[test]
    fn a_run_of_over_budget_frames_ends_with_an_upload() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let uploads = std::sync::Arc::new(AtomicU32::new(0));
        let seen = uploads.clone();
        let mut d = PhoneDisplay::new()
            .with_picture(move |_: &[u8]| {
                seen.fetch_add(1, Ordering::SeqCst);
                Some(0x7777)
            })
            .with_raster_budget(Duration::ZERO);
        let glass = shared();
        glass.lock().unwrap().rect(
            0.0,
            0.0,
            GLASS_W as f32,
            GLASS_H as f32,
            Color::rgba(0.1, 0.2, 0.3, 1.0),
            0.0,
        );
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 1);
        // A changing frame: the first MAX_BUDGET_SKIPS over-budget ticks keep
        // the old picture, the next one goes up anyway (a frozen screen is
        // worse than one slow frame).
        for i in 0..MAX_BUDGET_SKIPS {
            glass.lock().unwrap().rect(
                10.0 + i as f32 * 5.0,
                10.0,
                20.0,
                20.0,
                Color::rgba(1.0, 0.0, 0.0, 1.0),
                4.0,
            );
            assert!(d.tick(&vh, 1.0, true, &glass));
        }
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "kept back while the run is short");
        glass.lock().unwrap().rect(60.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 2, "uploaded after the run");
        assert_eq!(d.over_budget_run, 0, "the run starts over");
    }

    #[test]
    fn a_changed_draw_list_that_rasterizes_the_same_pixels_is_not_uploaded_again() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let uploads = std::sync::Arc::new(AtomicU32::new(0));
        let seen = uploads.clone();
        let mut d = PhoneDisplay::new()
            .with_picture(move |_: &[u8]| {
                seen.fetch_add(1, Ordering::SeqCst);
                Some(0x7777)
            })
            .with_raster_budget(Duration::from_secs(60));
        let glass = shared();
        glass.lock().unwrap().cmds = vec![DrawCmd::Rect {
            x: 0.0,
            y: 0.0,
            w: GLASS_W as f32,
            h: GLASS_H as f32,
            color: Color::rgba(0.1, 0.2, 0.3, 1.0),
            rounding: 0.0,
        }];
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "the first frame goes up");
        // Another op that is off the glass: the draw list changes, the pixels
        // do not.
        glass.lock().unwrap().cmds.push(DrawCmd::Rect {
            x: -200.0,
            y: -200.0,
            w: 50.0,
            h: 50.0,
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            rounding: 0.0,
        });
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "same pixels: not uploaded again");
        // A visible change goes up.
        glass.lock().unwrap().cmds.push(DrawCmd::Rect {
            x: 10.0,
            y: 10.0,
            w: 20.0,
            h: 20.0,
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            rounding: 0.0,
        });
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn joaat_matches_the_game_texture_hash() {
        assert_eq!(joaat("weapon_pistol"), 0x1B06_D571);
        assert_eq!(joaat("WEAPON_PISTOL"), 0x1B06_D571);
        assert_eq!(joaat("adder"), 0xB779_A091);
    }

    #[test]
    fn the_screen_goes_up_as_one_picture_and_one_sprite_per_frame() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let uploads = std::sync::Arc::new(AtomicU32::new(0));
        let seen = uploads.clone();
        let mut d = PhoneDisplay::new()
            .with_picture(move |pixels: &[u8]| {
                assert_eq!(pixels.len(), (GLASS_W * GLASS_H * 4) as usize);
                assert_eq!(pixels[3], 255, "opaque");
                seen.fetch_add(1, Ordering::SeqCst);
                Some(0x7777)
            })
            // Unbudgeted: a debug build's rasterizer is slower than the 8 ms limit.
            .with_raster_budget(Duration::from_secs(60));
        let glass = shared();
        glass
            .lock()
            .unwrap()
            .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.1, 0.2, 0.3, 1.0), 0.0);
        // The frame is rasterized and uploaded once, then three warm-up
        // frames and the bind draw the same picture: one sprite each.
        for _ in 0..3 {
            assert!(d.tick(&vh, 1.0, true, &glass));
        }
        assert!(d.is_on_glass());
        assert_eq!(uploads.load(Ordering::SeqCst), 1, "an unchanged frame is not uploaded again");
        {
            let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
            let sprites: Vec<_> = calls
                .iter()
                .filter(|(h, _)| *h == native::DRAW_SCRIPT_SPRITE_WITH_UV)
                .collect();
            assert_eq!(sprites.len(), 3, "one sprite per frame, whatever the UI has");
            assert_eq!(sprites[0].1[0], 0x7777, "the picture key");
            assert_eq!(sprites[0].1[1], joaat(GLASS_PICTURE) as i32 as u64);
            assert_eq!(f(&sprites[0].1, 2), 0.5);
            assert_eq!(f(&sprites[0].1, 4), 1.0);
            assert_eq!(&sprites[0].1[11..15], &[0u64, 0, 1.0f32.to_bits() as u64, 1.0f32.to_bits() as u64]);
        }
        // A new frame is uploaded again.
        glass
            .lock()
            .unwrap()
            .rect(10.0, 10.0, 20.0, 20.0, Color::rgba(1.0, 0.0, 0.0, 1.0), 4.0);
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert_eq!(uploads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_phone_target_is_bound_after_three_frames_and_restored_on_close() {
        let _one_at_a_time = TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.unwrap();
        let mut d = PhoneDisplay::new().with_atlas(atlas());
        let glass = shared();
        glass
            .lock()
            .unwrap()
            .rect(0.0, 0.0, GLASS_W as f32, GLASS_H as f32, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0);
        for _ in 0..2 {
            assert!(d.tick(&vh, 1.0, true, &glass));
            assert!(!d.is_on_glass(), "warm-up frames draw without binding");
        }
        assert_eq!(RT.load(Ordering::SeqCst), 9, "the phone keeps its own target while warming");
        assert!(d.tick(&vh, 1.0, true, &glass));
        assert!(d.is_on_glass());
        assert_eq!(RT.load(Ordering::SeqCst), 5, "our target is bound to the phone");

        // Closing gives the phone its old target back and frees ours.
        assert!(!d.tick(&vh, 2.0, false, &glass));
        assert!(!d.is_on_glass());
        assert_eq!(RT.load(Ordering::SeqCst), 9);
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        assert!(calls
            .iter()
            .any(|(h, a)| *h == native::DEALLOCATE_RENDER_TARGET && a == &vec![5]));
        let bind = calls
            .iter()
            .find(|(h, _)| *h == native::UPDATE_RENDER_TARGET_ON_ENTITY)
            .unwrap();
        assert_eq!(bind.1, vec![0x20, 0, 0, 5]);
    }
}
