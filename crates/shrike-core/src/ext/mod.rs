//! QuickJS extension runtime: the Extend layer described in DESIGN §5.1.
//!
//! Extensions are JavaScript (TypeScript compiled to a bundle) running in an
//! embedded QuickJS context. They can only observe Core through the `shrike`
//! global - they never see an entity handle or call a native directly:
//!
//! ```js
//! shrike.log("hello from QuickJS");
//! shrike.host.emit("shrike.hello", { text: "Hello World" });
//! shrike.onTick(function (dt) { ... });
//! shrike.ui.rect(x, y, w, h, r, g, b, a, rounding);
//! shrike.ui.text(x, y, "Hello", 20, r, g, b, a, 0, 1);
//! shrike.ui.viewport();     // [w, h]
//! shrike.phone.tileTapped(); // Core: the phone tile was tapped (app screen)
//! shrike.phone.isOpen();    // host: the game phone is open
//! shrike.phone.screenPixels(); // [x, y, w, h] of the phone screen in overlay px
//! shrike.toast("saved");    // bottom-right toast ("info" | "success" | "warning" | "error")
//! shrike.now();             // microseconds since the runtime started
//! shrike.profile("work", fn)();  // timed span in the DebugUI flame view
//! shrike.debug.metric("phone", "frames", 12, "f");  // DebugUI Custom page
//! shrike.ui.rectOutline / line / gradient / clip / unclip / textMax  // drawing primitives
//! ```
//!
//! Every entry into JS (load, tick) runs under a wall-clock budget: a runaway
//! extension is interrupted and logged instead of freezing the game tick.

use crate::debug::{Metric, Note, Span};
use crate::phone::PhoneShared;
use crate::ui::{Color, SharedUi};
use rquickjs::{Context, Function, Runtime, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod assets;
mod bindings;
pub use assets::resolve_asset_in;
#[cfg(test)]
mod tests;

/// The shim: the JavaScript `shrike` object the extensions see. It calls the
/// `__shrike_*` globals installed in [`bindings`].
const SHIM: &str = include_str!("shim.js");


/// Wall-clock budget for one entry into JS (load or tick).
pub const BUDGET_MS: u64 = 50;

/// Consecutive failures after which an extension is degraded: its tick and
/// draw callbacks are skipped (and its app screen closed) until it is loaded
/// again. One extension's failures never stop the others: every tick, draw,
/// bus handler and resume callback is caught on its own.
pub const DEGRADE_AFTER: u32 = 3;

/// Health of one extension: consecutive failures and whether it was degraded.
#[derive(Default, Clone, Debug)]
struct ExtHealth {
    errors: u32,
    degraded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtError {
    Engine(String),
    Load { name: String, message: String },
}

impl std::fmt::Display for ExtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Engine(msg) => write!(f, "extension engine error: {msg}"),
            Self::Load { name, message } => write!(f, "extension '{name}' failed to load: {message}"),
        }
    }
}

impl std::error::Error for ExtError {}

#[derive(Default)]
struct Shared {
    logs: Vec<String>,
    emitted: Vec<(String, String)>,
    /// `shrike.toast(text, kind)` calls waiting for Core's tick.
    toasts: Vec<(String, String)>,
    /// `shrike.debug.metric` / `shrike.debug.note` calls of the current tick.
    metrics: Vec<Metric>,
    notes: Vec<Note>,
    deadline: Option<Instant>,
    interrupted: bool,
    /// When the current entry into JS (load or tick) started.
    started: Option<Instant>,
    /// Open `profile` / `spanBegin` / extension ticks, with their start in
    /// microseconds since `started`.
    span_stack: Vec<(String, u64)>,
    /// Spans completed during the current tick.
    spans: Vec<Span>,
    /// The extension whose code is running (its bundle id; `phone:<app>`
    /// while a phone app draws).
    cur_ext: String,
    /// The package's `extensions/` folder, for resolving `assets/` files.
    ext_dir: Option<std::path::PathBuf>,
    /// HTTP requests started by `shrike.http.fetch` (`net.rs`).
    http: std::sync::Arc<crate::net::Http>,
    /// Host allowlists from the manifests' `"net"` blocks, by extension id.
    /// An extension without an entry has no network access.
    net: std::collections::HashMap<String, crate::net::NetPolicy>,
    /// Phone app id -> the extension that registered it (`shrike.phone.app`).
    app_ext: std::collections::HashMap<String, String>,
    /// Fingerprint of the file last decoded into each `shrike.ui.picture` id.
    pictures: std::collections::HashMap<String, PictureStamp>,
    /// The game's language as Core last read it from the host
    /// (`shrike.game.language()`).
    language: String,
    /// The game's world clock as Core last read it from the host
    /// (`shrike.game.clock()`).
    game_time: Option<crate::api::GameTime>,
    /// When the runtime was created: the clock `shrike.now()` and the
    /// animations read (microseconds since).
    origin: Option<Instant>,
    /// Tweens of `shrike.anim` (`__shrike_anim_*`).
    anims: std::collections::HashMap<u32, crate::anim::Tween>,
    next_anim: u32,
    /// Keyed transitions of `shrike.anim.to`: key -> (tween id, target).
    transitions: std::collections::HashMap<String, (u32, f64)>,
    /// Timelines of `shrike.anim.sequence`.
    sequences: std::collections::HashMap<u32, crate::anim::Sequence>,
    next_seq: u32,
    /// `shrike.storage` (plain + DPAPI-sealed files under the data folder).
    storage: std::sync::Arc<crate::storage::Storage>,
    /// Extensions whose manifest grants the sealed `storage.secure` namespace.
    secure_storage: std::collections::HashSet<String>,
    /// URLs `shrike.host.openUrl` accepted, waiting for Core's tick to open
    /// them (the browser launch happens there, never inside a callback).
    open_urls: Vec<String>,
    /// Per-extension health: consecutive failures, degraded flag.
    health: std::collections::HashMap<String, ExtHealth>,
    /// The game operations of the tick in progress (`None` outside a tick,
    /// or when the host has no game access): set around `tick` /
    /// `phone_tick` so `__shrike_srk_call` can hand them to a module.
    game: Option<*mut (dyn crate::api::GameOps + 'static)>,
    /// True when the phone app's draw failed this tick (the last good frame
    /// is put back on the glass instead of a half-drawn one).
    draw_failed: bool,
    /// The app whose screen is the glass's published frame (empty: nothing is
    /// up). A failed draw of that same app leaves the published frame on the
    /// glass — the frame being built is thrown away — so no second copy of
    /// the frame is kept around; a failed draw of another app goes home.
    glass_app: String,
}

/// What a `shrike.ui.picture` id was decoded from (re-decode only on change).
#[derive(Clone, PartialEq)]
struct PictureStamp {
    path: String,
    len: u64,
    modified: Option<std::time::SystemTime>,
}


/// Run the microtasks a call queued (Vue schedules its re-render as a promise
/// job). Errors are logged instead of breaking the tick.
fn drain(ctx: &rquickjs::Ctx<'_>, shared: &std::rc::Rc<std::cell::RefCell<Shared>>) {
    if let Err(e) = ctx.drain_jobs() {
        shared
            .borrow_mut()
            .logs
            .push(format!("extension job error: {e}"));
    }
}

impl Shared {
    /// Record a failure of extension `ext` (`kind`: "tick", "draw", "bus",
    /// "resume"). Returns the log lines: the error itself, and once more the
    /// notice that the extension was degraded after [`DEGRADE_AFTER`]
    /// failures in a row. A failed draw marks this tick's phone frame failed.
    fn fail(&mut self, ext: &str, kind: &str, message: &str) -> Vec<String> {
        let key = if ext.is_empty() { "(unknown)" } else { ext };
        let entry = self.health.entry(key.to_string()).or_default();
        entry.errors = entry.errors.saturating_add(1);
        if kind == "draw" {
            self.draw_failed = true;
        }
        let mut lines = vec![match kind {
            "tick" => format!("tick error: {key}: {message}"),
            // A draw message already names the app ("phone app <id> error:
            // ..." / "phone screen: draw failed: ...").
            "draw" => message.to_string(),
            other => format!("{other} error: {key}: {message}"),
        }];
        if entry.errors >= DEGRADE_AFTER && !entry.degraded {
            entry.degraded = true;
            lines.push(format!(
                "extension {key} degraded after {} consecutive {kind} failures: its {kind} is skipped until it is reloaded",
                entry.errors
            ));
            self.toasts.push((
                format!(
                    "Extension {key} disabled ({kind} failed {} times, see log)",
                    entry.errors
                ),
                "error".to_string(),
            ));
        }
        lines
    }

    /// A clean call of `ext`: its consecutive failure count goes back to 0.
    /// A degraded extension stays degraded until it is loaded again.
    fn ok(&mut self, ext: &str) {
        if let Some(entry) = self.health.get_mut(ext) {
            if !entry.degraded {
                entry.errors = 0;
            }
        }
    }

    /// True when `ext` was degraded: its tick / draw is skipped.
    fn degraded(&self, ext: &str) -> bool {
        self.health.get(ext).is_some_and(|h| h.degraded)
    }

    /// Microseconds since the runtime was created (the clock of `shrike.now()`).
    fn clock_us(&self) -> u64 {
        self.origin.map(|o| o.elapsed().as_micros() as u64).unwrap_or(0)
    }

    /// Microseconds since the current entry into JS started.
    fn now_us(&self) -> u64 {
        self.started
            .map(|t| t.elapsed().as_micros() as u64)
            .unwrap_or(0)
    }

    /// Open a timed span (a `profile` wrapper, `spanBegin` or an extension tick).
    fn span_begin(&mut self, name: String) {
        let start = self.now_us();
        self.span_stack.push((name, start));
    }

    /// Close the innermost span and record it; its depth is the number of
    /// spans still open around it.
    fn span_end(&mut self) {
        let end = self.now_us();
        if let Some((name, start)) = self.span_stack.pop() {
            let depth = self.span_stack.len() as u8;
            self.spans.push(Span {
                name,
                start_us: start.min(u32::MAX as u64) as u32,
                dur_us: end.saturating_sub(start).min(u32::MAX as u64) as u32,
                depth,
            });
        }
    }
}

/// What one [`ExtRuntime::tick`] produced for the telemetry.
pub struct TickOutcome {
    /// Spans of the tick, sorted by `(depth, start_us)`: the `ext:<name>` tick
    /// spans first, then any `profile` spans nested inside them.
    pub spans: Vec<Span>,
    /// True when the tick hit the wall-clock budget and was interrupted.
    pub interrupted: bool,
}


/// Quote a string as a JavaScript string literal.
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A pending JS exception as a readable message (plus where it was thrown).
/// `rquickjs::Error::Exception` renders as the useless "Exception generated
/// by QuickJS"; the real message and stack live in the exception value the
/// runtime still holds, so catch it explicitly and log THAT — otherwise a
/// failing draw leaves nothing to debug from.
fn exception_detail(ctx: &rquickjs::Ctx<'_>) -> String {
    let v = ctx.catch();
    let mut out = String::new();
    if let Some(o) = v.as_object() {
        if let Ok(Some(m)) = o.get::<_, Option<String>>("message") {
            out.push_str(&m);
        }
        if let Ok(Some(s)) = o.get::<_, Option<String>>("stack") {
            let head: Vec<&str> = s.lines().take(8).collect();
            if !head.is_empty() {
                out.push('\n');
                out.push_str(&head.join("\n"));
            }
        }
    }
    if out.is_empty() {
        out.push_str(&format!("{v:?}"));
    }
    out
}

/// QuickJS ties its stack limit to the stack it was created on: `JS_NewRuntime`
/// records the stack pointer there and every call that would run below
/// `stack_top - stack_size` fails with "Maximum call stack size exceeded"
/// before a line of the function runs. VISE creates the plugin on one thread
/// and ticks it on the game's script thread (a different stack), so the stack
/// top is moved to the stack we are on now before every entry into JS. (This
/// is what rquickjs's `parallel` feature does on each `Context::with`; without
/// it the recorded top goes stale as soon as the caller's stack differs.)
fn refresh_stack_top(ctx: &rquickjs::Ctx<'_>) {
    unsafe {
        let rt = rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
        if !rt.is_null() {
            rquickjs::qjs::JS_UpdateStackTop(rt);
        }
    }
}

/// A QuickJS runtime holding all loaded extensions.
pub struct ExtRuntime {
    _rt: Runtime,
    ctx: Context,
    shared: Rc<RefCell<Shared>>,
    /// The phone display: its glass frame is where the apps draw, and where
    /// the last good frame is put back when a draw fails.
    phone: Arc<PhoneShared>,
}

impl ExtRuntime {
    pub fn new(
        ui: SharedUi,
        phone: Arc<PhoneShared>,
        apps: Arc<crate::apps::Apps>,
        storage: Arc<crate::storage::Storage>,
        language: &crate::api::GameLanguage,
        srk: crate::srk::SrkShared,
    ) -> Result<Self, ExtError> {
        let rt = Runtime::new().map_err(|e| ExtError::Engine(e.to_string()))?;
        let shared = Rc::new(RefCell::new(Shared {
            language: language.tag.clone(),
            origin: Some(Instant::now()),
            storage,
            ..Shared::default()
        }));
        {
            let s = shared.clone();
            rt.set_interrupt_handler(Some(Box::new(move || {
                let mut s = s.borrow_mut();
                let over = s.deadline.map(|d| Instant::now() > d).unwrap_or(false);
                if over {
                    s.interrupted = true;
                }
                over
            })));
        }
        let ctx = Context::full(&rt).map_err(|e| ExtError::Engine(e.to_string()))?;
        let install = ctx.with(|ctx| bindings::install(&ctx, &shared, &ui, &phone, &apps, &srk));
        install.map_err(|e| ExtError::Engine(e.to_string()))?;

        let _ = &apps;
        Ok(Self {
            _rt: rt,
            ctx,
            shared,
            phone,
        })
    }

    fn begin(&self) {
        let mut s = self.shared.borrow_mut();
        s.interrupted = false;
        let now = Instant::now();
        s.deadline = Some(now + Duration::from_millis(BUDGET_MS));
        s.started = Some(now);
        s.span_stack.clear();
        s.spans.clear();
    }

    fn end(&self) {
        let mut s = self.shared.borrow_mut();
        s.deadline = None;
        s.started = None;
        s.game = None;
    }

    /// Publish the game operations for the entry into JS that is about to
    /// start (`end` clears them).
    fn set_game(&self, game: Option<&mut dyn crate::api::GameOps>) {
        // SAFETY: the lifetime is erased only; the pointer is dereferenced
        // within the tick / phone tick that set it (cleared by `end`).
        self.shared.borrow_mut().game = game.map(|g| unsafe { std::mem::transmute::<&mut dyn crate::api::GameOps, *mut (dyn crate::api::GameOps + 'static)>(g) });
    }

    /// Evaluate an extension bundle. Errors are returned, not thrown.
    pub fn load(&self, name: &str, source: &str) -> Result<(), ExtError> {
        self.begin();
        {
            let mut s = self.shared.borrow_mut();
            s.cur_ext = name.to_string();
            // A reloaded extension gets a clean slate: not degraded, no
            // failure count carried over from the old bundle.
            s.health.remove(name);
        }
        let result = self.ctx.with(|ctx| {
            refresh_stack_top(&ctx);
            // Tell the shim which bundle is loading, so its `onTick`
            // callbacks are attributed to this extension.
            let _ = ctx.eval::<Value, _>(format!("shrike._enter({})", js_string(name)));
            let result = ctx.eval::<Value, _>(source).map(|_| ());
            drain(&ctx, &self.shared);
            result
        });
        let interrupted = self.shared.borrow().interrupted;
        self.end();
        match result {
            Ok(_) => {
                if interrupted {
                    Ok(())
                } else {
                    Ok(())
                }
            }
            Err(e) => Err(ExtError::Load {
                name: name.to_string(),
                message: if interrupted {
                    format!("interrupted after {BUDGET_MS} ms (runaway extension?)")
                } else {
                    e.to_string()
                },
            }),
        }
    }

    /// Run every registered `onTick` callback once. Each callback is timed
    /// (span `ext:<name>`) and `shrike.profile` spans nested inside it are
    /// recorded as well.
    pub fn tick(&self, dt: f64) -> TickOutcome {
        self.tick_with(dt, None)
    }

    /// [`Self::tick`] with the host's game operations (handed to modules that
    /// declare the `game` permission).
    pub fn tick_with(
        &self,
        dt: f64,
        game: Option<&mut dyn crate::api::GameOps>,
    ) -> TickOutcome {
        self.set_game(game);
        self.begin();
        let result = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            refresh_stack_top(&ctx);
            let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
            let tick: Function = shrike.get("_tick")?;
            tick.call::<_, ()>((dt,))?;
            drain(&ctx, &self.shared);
            Ok(())
        });
        let (interrupted, mut spans) = {
            let mut s = self.shared.borrow_mut();
            if s.interrupted {
                // The budget ran out inside one extension's callback (QuickJS
                // raises an uncatchable error): count it against the extension
                // that was running, so a runaway one is put out of service.
                let ext = s.cur_ext.clone();
                let message = format!("interrupted after {BUDGET_MS} ms (runaway extension?)");
                let lines = s.fail(&ext, "tick", &message);
                s.logs.extend(lines);
            }
            (s.interrupted, std::mem::take(&mut s.spans))
        };
        if let Err(e) = &result {
            // A tick that throws must not vanish either: without the real
            // message the log only says "Exception generated by QuickJS".
            let detail = if !interrupted && matches!(e, rquickjs::Error::Exception) {
                self.ctx.with(|ctx| exception_detail(&ctx))
            } else {
                e.to_string()
            };
            let mut s = self.shared.borrow_mut();
            if !interrupted {
                let ext = s.cur_ext.clone();
                if ext.is_empty() {
                    s.logs.push(format!("extension tick failed: {detail}"));
                } else {
                    let lines = s.fail(&ext, "tick", &detail);
                    s.logs.extend(lines);
                }
            }
        }
        self.end();
        spans.sort_by_key(|s| (s.depth, s.start_us));
        TickOutcome { spans, interrupted }
    }

    /// Run every `shrike.phone.app` draw callback once. While this runs the
    /// ui ops of the extensions go to the phone display's frame. Returns true
    /// when the call went through.
    pub fn phone_tick(&self) -> bool {
        self.phone_tick_with(None)
    }

    /// [`Self::phone_tick`] with the host's game operations.
    pub fn phone_tick_with(&self, game: Option<&mut dyn crate::api::GameOps>) -> bool {
        self.set_game(game);
        self.begin();
        self.shared.borrow_mut().draw_failed = false;
        // While the draw callbacks run the ui ops go to the phone's glass.
        self.phone.drawing.store(true, std::sync::atomic::Ordering::SeqCst);
        let result = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            refresh_stack_top(&ctx);
            let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
            let tick: Function = shrike.get("_phoneTick")?;
            tick.call::<_, ()>(())?;
            drain(&ctx, &self.shared);
            Ok(())
        });
        self.phone.drawing.store(false, std::sync::atomic::Ordering::SeqCst);
        let interrupted = self.shared.borrow().interrupted;
        if interrupted || result.is_err() {
            // A draw that throws (or runs past the budget: QuickJS raises an
            // uncatchable exception) must not vanish: without this line the
            // app screen simply stays blank and nothing says why. It counts
            // against the app's extension; after DEGRADE_AFTER failures in a
            // row the extension is degraded (its app screen closes) until it
            // is reloaded.
            let detail = if interrupted {
                format!("phone screen: draw interrupted after {BUDGET_MS} ms")
            } else {
                let e = result.as_ref().err().expect("checked above");
                let d = if matches!(e, rquickjs::Error::Exception) {
                    self.ctx.with(|ctx| exception_detail(&ctx))
                } else {
                    e.to_string()
                };
                format!("phone screen: draw failed: {d}")
            };
            let mut s = self.shared.borrow_mut();
            // `cur_ext` is the app id while a phone app draws: its owner is
            // the extension that registered it.
            let ext = s
                .app_ext
                .get(&s.cur_ext)
                .cloned()
                .unwrap_or_else(|| s.cur_ext.clone());
            let lines = s.fail(&ext, "draw", &detail);
            s.logs.extend(lines);
        }
        // Phone display: a failed draw puts the last good frame of that app
        // back on the glass (no half-drawn screen, no closed screen); a clean
        // draw becomes the new last good frame.
        let failed = self.shared.borrow().draw_failed;
        let active = self.phone.active().unwrap_or_default();
        {
            let mut frame = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            let mut s = self.shared.borrow_mut();
            // The frame being built (the published one when phone_tick runs
            // outside a tick, e.g. in tests).
            if failed {
                if !active.is_empty() && s.glass_app == active {
                    // Same app as the published frame: throw the half-drawn
                    // frame away, the published one (its last good frame)
                    // stays on the glass.
                    frame.discard();
                } else {
                    // Another app's frame (or nothing) is published: go home.
                    frame.clear();
                    frame.commit();
                    s.glass_app.clear();
                }
            } else if frame.cmds_mut().is_empty() {
                s.glass_app.clear();
            } else {
                s.glass_app = active;
            }
        }
        self.end();
        result.is_ok() && !failed
    }

    /// Run the `shrike.onResume` callbacks (the pause menu closed).
    pub fn fire_resumed(&self) {
        self.begin();
        let result = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            refresh_stack_top(&ctx);
            let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
            let f: Function = shrike.get("_resumed")?;
            f.call::<_, ()>(())?;
            drain(&ctx, &self.shared);
            Ok(())
        });
        if let Err(e) = result {
            self.shared
                .borrow_mut()
                .logs
                .push(format!("onResume failed: {e}"));
        }
        self.end();
    }

    /// Lines extensions asked to log.
    pub fn take_logs(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.borrow_mut().logs)
    }

    /// URLs `shrike.host.openUrl` accepted since the last call. Core opens
    /// them after the callbacks have returned: launching the browser blocks
    /// for tens of milliseconds when it starts, which inside a phone app's
    /// draw callback ran the tick past its 50 ms budget.
    pub fn take_open_urls(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.borrow_mut().open_urls)
    }

    /// Spans recorded during the last [`ExtRuntime::phone_tick`]: the app draw
    /// callbacks (`ext:phone:<id>`) and the spans they opened (the UI kit's
    /// phases), cleared. Their offsets are microseconds since that draw began.
    pub fn take_phone_spans(&self) -> Vec<Span> {
        std::mem::take(&mut self.shared.borrow_mut().spans)
    }

    /// Events extensions sent to the host (`shrike.host.emit`), as (name,
    /// JSON payload).
    pub fn take_emitted(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.shared.borrow_mut().emitted)
    }

    /// Toast requests (`shrike.toast`), as (text, kind).
    pub fn take_toasts(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.shared.borrow_mut().toasts)
    }

    /// Metrics published with `shrike.debug.metric` since the last call.
    pub fn take_metrics(&self) -> Vec<Metric> {
        std::mem::take(&mut self.shared.borrow_mut().metrics)
    }

    /// Notes published with `shrike.debug.note` since the last call.
    pub fn take_notes(&self) -> Vec<Note> {
        std::mem::take(&mut self.shared.borrow_mut().notes)
    }

    /// Evaluate `code` in the extension context (the dev server's console) and
    /// return the JSON text of its value, or `error: ...`.
    pub fn eval(&self, code: &str) -> String {
        self.begin();
        let result = self.ctx.with(|ctx| -> rquickjs::Result<String> {
            refresh_stack_top(&ctx);
            let value: Value = ctx.eval(code)?;
            drain(&ctx, &self.shared);
            match ctx.json_stringify(value)? {
                Some(json) => json.get::<String>(),
                None => Ok("undefined".to_string()),
            }
        });
        self.end();
        match result {
            Ok(text) => text,
            Err(err) => format!("error: {err}"),
        }
    }

    /// Number of live extensions that registered at least one tick callback.
    pub fn tick_listeners(&self) -> usize {
        self.ctx
            .with(|ctx| -> rquickjs::Result<usize> {
                refresh_stack_top(&ctx);
                ctx.eval::<usize, _>("shrike._count()")
            })
            .unwrap_or(0)
    }

    /// The extension that registered the phone app `app` (`shrike.phone.app`).
    pub fn app_owner(&self, app: &str) -> Option<String> {
        self.shared.borrow().app_ext.get(app).cloned()
    }

    /// Names of the extensions that were degraded (their tick and draw
    /// callbacks are skipped until they are loaded again).
    pub fn degraded_extensions(&self) -> Vec<String> {
        self.shared
            .borrow()
            .health
            .iter()
            .filter(|(_, h)| h.degraded)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Remember the package's `extensions/` folder so extensions can open
    /// `assets/` files (`shrike.phone.video`).
    /// The hosts extension `id` may talk to (`"net": { "allow": [...] }` in
    /// its manifest); replaces any earlier policy.
    pub fn set_net_policy(&self, id: &str, allow: Vec<String>) {
        self.shared
            .borrow_mut()
            .net
            .insert(id.to_string(), crate::net::NetPolicy { allow });
    }

    /// Forget every extension's network policy (called when the extensions
    /// are reloaded, before the manifests are parsed again).
    pub fn clear_net_policies(&self) {
        let mut s = self.shared.borrow_mut();
        s.net.clear();
        s.app_ext.clear();
    }

    /// Whether `id` may use the sealed `shrike.storage.secure` namespace
    /// (its manifest says `"storage": { "secure": true }`).
    pub fn set_storage_policy(&self, id: &str, secure: bool) {
        let mut s = self.shared.borrow_mut();
        if secure {
            s.secure_storage.insert(id.to_string());
        } else {
            s.secure_storage.remove(id);
        }
    }

    /// Forget every extension's storage grant (reload).
    pub fn clear_storage_policies(&self) {
        self.shared.borrow_mut().secure_storage.clear();
    }

    pub fn set_extensions_dir(&self, dir: &std::path::Path) {
        self.shared.borrow_mut().ext_dir = Some(dir.to_path_buf());
    }

    /// The game's language changed (the host reported a new one): the next
    /// `shrike.game.language()` call sees the new value.
    pub fn set_language(&self, language: &crate::api::GameLanguage) {
        self.shared.borrow_mut().language = language.tag.clone();
    }

    /// The game's world clock changed (Core re-read it this tick): the next
    /// `shrike.game.clock()` call sees the new value.
    pub fn set_game_time(&self, time: Option<crate::api::GameTime>) {
        self.shared.borrow_mut().game_time = time;
    }
}

impl std::fmt::Debug for ExtRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtRuntime").finish_non_exhaustive()
    }
}

