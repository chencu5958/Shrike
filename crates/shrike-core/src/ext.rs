//! QuickJS extension runtime: the Extend layer described in DESIGN §5.1.
//!
//! Extensions are JavaScript (TypeScript compiled to a bundle) running in an
//! embedded QuickJS context. They can only observe Core through the `shrike`
//! global - they never see an entity handle or call a native directly:
//!
//! ```js
//! shrike.log("hello from QuickJS");
//! shrike.emit("shrike.hello", { text: "Hello World" });
//! shrike.onTick(function (dt) { ... });
//! shrike.command({ kind: "stand_down" });
//! shrike.ui.rect(x, y, w, h, r, g, b, a, rounding);
//! shrike.ui.text(x, y, "Hello", 20, r, g, b, a, 0, 1);
//! shrike.ui.viewport();     // [w, h]
//! shrike.phone.open();      // Core: the phone tile was tapped (app screen)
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

/// Wall-clock budget for one entry into JS (load or tick).
pub const BUDGET_MS: u64 = 50;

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
    commands: Vec<String>,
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
}

const SHIM: &str = r#"
var shrike = (function () {
  var ticks = [];
  var apps = [];
  var cur = "";
  var lastActive = "";
  return {
    log: function (m) { __shrike_log(String(m)); },
    emit: function (n, p) { __shrike_emit(String(n), JSON.stringify(p === undefined ? null : p)); },
    command: function (c) { __shrike_command(JSON.stringify(c)); },
    toast: function (m, kind) {
      __shrike_toast(String(m), (kind === undefined || kind === null) ? "" : String(kind));
    },
    onTick: function (f) { ticks.push({ name: cur, fn: f }); },
    now: function () { return __shrike_now(); },
    profile: function (name, fn) {
      return function (dt) {
        __shrike_span_begin(String(name));
        try { return fn.call(this, dt); } finally { __shrike_span_end(); }
      };
    },
    spanBegin: function (name) { __shrike_span_begin(String(name)); },
    spanEnd: function () { __shrike_span_end(); },
    debug: {
      metric: function (section, name, value, unit) {
        __shrike_debug_metric(
          String(section),
          String(name),
          Number(value),
          (unit === undefined || unit === null) ? "" : String(unit)
        );
      },
      note: function (section, text) {
        __shrike_debug_note(String(section), String(text));
      }
    },
    ui: {
      rect: function (x, y, w, h, r, g, b, a, rounding) {
        __shrike_ui_rect([x, y, w, h, r, g, b, a, rounding || 0]);
      },
      rectOutline: function (x, y, w, h, r, g, b, a, rounding, thickness) {
        __shrike_ui_outline([x, y, w, h, r, g, b, a, rounding || 0, thickness || 1]);
      },
      line: function (x1, y1, x2, y2, r, g, b, a, thickness) {
        __shrike_ui_line([x1, y1, x2, y2, r, g, b, a, thickness || 1]);
      },
      gradient: function (x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir) {
        __shrike_ui_gradient([x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir || 0]);
      },
      clip: function (x, y, w, h) {
        __shrike_ui_clip([x, y, w, h]);
      },
      unclip: function () { __shrike_ui_unclip(); },
      text: function (x, y, t, size, r, g, b, a, align, weight) {
        __shrike_ui_text([x, y, size, r, g, b, a, align || 0, weight || 0], String(t));
      },
      textMax: function (x, y, t, size, r, g, b, a, align, weight, maxWidth) {
        __shrike_ui_text_max([x, y, size, r, g, b, a, align || 0, weight || 0, maxWidth || 0], String(t));
      },
      viewport: function () { return __shrike_ui_viewport(); },
      layout: function (json) { return __shrike_ui_layout(String(json)); },
      measureText: function (t, size, weight) { return __shrike_ui_measure(String(t), Number(size), Number(weight) || 0); }
    },
    phone: {
      open: function () { return __shrike_phone_open(); },
      isOpen: function () { return __shrike_phone_live(); },
      screenRect: function () { return __shrike_phone_rect(); },
      screenPixels: function () {
        var r = __shrike_phone_rect();
        var v = __shrike_ui_viewport();
        return [
          Math.round(r[0] * v[0]),
          Math.round(r[1] * v[1]),
          Math.round(r[2] * v[0]),
          Math.round(r[3] * v[1])
        ];
      },
      // The phone display's size in pixels (the drawing area of `app`).
      size: function () { return __shrike_phone_size(); },
      // Register an app: a tile `label` on the phone home grid plus `draw(w, h, taps)`,
      // called every tick with the display size and the tile launches since the last
      // tick. Inside `draw` the ordinary shrike.ui.* calls go to the phone display
      // instead of the overlay. Returning without drawing closes the screen.
      // Close the active app's screen: back to the phone home.
      close: function () { __shrike_phone_close(); },
      app: function (id, label, draw) {
        var sid = String(id);
        var text = (label === undefined || label === null) ? "" : String(label);
        apps.push({ id: sid, label: text, draw: draw });
        __shrike_phone_app(sid, text);
      }
    },
    _enter: function (name) { cur = name; },
    _count: function () { return ticks.length; },
    _tick: function (dt) {
      for (var i = 0; i < ticks.length; i++) {
        var t = ticks[i];
        __shrike_ext_begin(t.name);
        try { t.fn(dt); } catch (e) { __shrike_log("tick error: " + e); } finally { __shrike_ext_end(); }
      }
    },
    _phoneTick: function () {
      // Only the app whose screen is up draws (the phone's active app). Its
      // callback gets the launches since the last tick and `opened` (true on
      // the first tick of this opening). Drawing nothing closes the screen
      // and returns to the phone home.
      var size = __shrike_phone_size();
      var active = __shrike_phone_active();
      var opened = active !== "" && active !== lastActive;
      lastActive = active;
      for (var i = 0; i < apps.length; i++) {
        var a = apps[i];
        if (a.id !== active) continue;
        var taps = __shrike_phone_taps(a.id);
        var before = __shrike_phone_ops();
        __shrike_ext_begin("phone:" + a.id);
        try {
          if (typeof a.draw === "function") a.draw(size[0], size[1], taps, opened);
        } catch (e) {
          __shrike_log("phone app " + a.id + " error: " + e);
        } finally { __shrike_ext_end(); }
        if (__shrike_phone_ops() === before) {
          __shrike_phone_done(a.id);
          lastActive = "";
        }
      }
    }
  };
})();
"#;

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

/// Where the next ui op goes: the phone display while an app draws its
/// screen, otherwise the overlay frame.
fn target(ui: &SharedUi, phone: &Arc<PhoneShared>) -> SharedUi {
    if phone.is_drawing() {
        phone.glass.clone()
    } else {
        ui.clone()
    }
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

/// A QuickJS runtime holding all loaded extensions.
pub struct ExtRuntime {
    _rt: Runtime,
    ctx: Context,
    shared: Rc<RefCell<Shared>>,
}

impl ExtRuntime {
    pub fn new(ui: SharedUi, phone: Arc<PhoneShared>) -> Result<Self, ExtError> {
        let rt = Runtime::new().map_err(|e| ExtError::Engine(e.to_string()))?;
        let shared = Rc::new(RefCell::new(Shared::default()));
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

        let install = ctx.with(|ctx| -> rquickjs::Result<()> {
            let globals = ctx.globals();
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_log",
                    Function::new(ctx.clone(), move |msg: String| {
                        s.borrow_mut().logs.push(msg);
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_emit",
                    Function::new(ctx.clone(), move |name: String, payload: String| {
                        s.borrow_mut().emitted.push((name, payload));
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_command",
                    Function::new(ctx.clone(), move |json: String| {
                        s.borrow_mut().commands.push(json);
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_toast",
                    Function::new(ctx.clone(), move |text: String, kind: String| {
                        s.borrow_mut().toasts.push((text, kind));
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_ext_begin",
                    Function::new(ctx.clone(), move |name: String| {
                        s.borrow_mut().span_begin(format!("ext:{name}"));
                    })?,
                )?;
            }
            {
                let origin = Instant::now();
                globals.set(
                    "__shrike_now",
                    Function::new(ctx.clone(), move || -> f64 {
                        origin.elapsed().as_micros() as f64
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_ext_end",
                    Function::new(ctx.clone(), move || {
                        s.borrow_mut().span_end();
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_span_begin",
                    Function::new(ctx.clone(), move |name: String| {
                        s.borrow_mut().span_begin(name);
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_span_end",
                    Function::new(ctx.clone(), move || {
                        s.borrow_mut().span_end();
                    })?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_debug_metric",
                    Function::new(
                        ctx.clone(),
                        move |section: String, name: String, value: f64, unit: String| {
                            s.borrow_mut().metrics.push(Metric {
                                section,
                                name,
                                value,
                                unit,
                            });
                        },
                    )?,
                )?;
            }
            {
                let s = shared.clone();
                globals.set(
                    "__shrike_debug_note",
                    Function::new(ctx.clone(), move |section: String, text: String| {
                        s.borrow_mut().notes.push(Note { section, text });
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_rect",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 8 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.rect(
                            v[0] as f32,
                            v[1] as f32,
                            v[2] as f32,
                            v[3] as f32,
                            Color::rgba(v[4] as f32, v[5] as f32, v[6] as f32, v[7] as f32),
                            v.get(8).copied().unwrap_or(0.0) as f32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_text",
                    Function::new(ctx.clone(), move |v: Vec<f64>, text: String| {
                        if v.len() < 7 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.text(
                            v[0] as f32,
                            v[1] as f32,
                            text,
                            v[2] as f32,
                            Color::rgba(v[3] as f32, v[4] as f32, v[5] as f32, v[6] as f32),
                            v.get(7).copied().unwrap_or(0.0) as i32,
                            v.get(8).copied().unwrap_or(0.0) as i32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_outline",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 9 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.rect_outline(
                            v[0] as f32,
                            v[1] as f32,
                            v[2] as f32,
                            v[3] as f32,
                            Color::rgba(v[4] as f32, v[5] as f32, v[6] as f32, v[7] as f32),
                            v[8] as f32,
                            v.get(9).copied().unwrap_or(1.0) as f32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_line",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 9 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.line(
                            v[0] as f32,
                            v[1] as f32,
                            v[2] as f32,
                            v[3] as f32,
                            Color::rgba(v[4] as f32, v[5] as f32, v[6] as f32, v[7] as f32),
                            v[8] as f32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_gradient",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 13 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.gradient_rect(
                            v[0] as f32,
                            v[1] as f32,
                            v[2] as f32,
                            v[3] as f32,
                            Color::rgba(v[4] as f32, v[5] as f32, v[6] as f32, v[7] as f32),
                            Color::rgba(v[8] as f32, v[9] as f32, v[10] as f32, v[11] as f32),
                            v[12] as i32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_clip",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 4 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.push_clip(v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32);
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_unclip",
                    Function::new(ctx.clone(), move || {
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.pop_clip();
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_text_max",
                    Function::new(ctx.clone(), move |v: Vec<f64>, text: String| {
                        if v.len() < 7 {
                            return;
                        }
                        let ui = target(&ui, &phone);
                        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        frame.text_max(
                            v[0] as f32,
                            v[1] as f32,
                            text,
                            v[2] as f32,
                            Color::rgba(v[3] as f32, v[4] as f32, v[5] as f32, v[6] as f32),
                            v.get(7).copied().unwrap_or(0.0) as i32,
                            v.get(8).copied().unwrap_or(0.0) as i32,
                            v.get(9).copied().unwrap_or(0.0) as f32,
                        );
                    })?,
                )?;
            }
            {
                let ui = ui.clone();
                let phone = phone.clone();
                globals.set(
                    "__shrike_ui_viewport",
                    Function::new(ctx.clone(), move || -> Vec<f64> {
                        let ui = target(&ui, &phone);
                        let frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        vec![frame.width as f64, frame.height as f64]
                    })?,
                )?;
            }
            {
                globals.set(
                    "__shrike_ui_layout",
                    Function::new(ctx.clone(), move |json: String| -> String {
                        crate::layout::layout(&json)
                    })?,
                )?;
            }
            {
                globals.set(
                    "__shrike_ui_measure",
                    Function::new(ctx.clone(), move |text: String, size: f64, weight: i32| -> f64 {
                        crate::layout::measure(&text, size as f32, weight) as f64
                    })?,
                )?;
            }
            {
                let tapped = phone.clone();
                globals.set(
                    "__shrike_phone_open",
                    Function::new(ctx.clone(), move || -> bool {
                        tapped.tapped.load(Ordering::SeqCst)
                    })?,
                )?;
            }
            {
                let live = phone.clone();
                globals.set(
                    "__shrike_phone_live",
                    Function::new(ctx.clone(), move || -> bool { live.is_open() })?,
                )?;
            }
            {
                let live = phone.clone();
                globals.set(
                    "__shrike_phone_rect",
                    Function::new(ctx.clone(), move || -> Vec<f64> {
                        live.rect().iter().map(|v| *v as f64).collect()
                    })?,
                )?;
            }
            {
                globals.set(
                    "__shrike_phone_size",
                    Function::new(ctx.clone(), move || -> Vec<f64> {
                        vec![crate::phone::GLASS_W as f64, crate::phone::GLASS_H as f64]
                    })?,
                )?;
            }
            {
                let apps = phone.clone();
                globals.set(
                    "__shrike_phone_app",
                    Function::new(ctx.clone(), move |id: String, label: String| {
                        apps.add_app(&id, &label);
                    })?,
                )?;
            }
            {
                let active = phone.clone();
                globals.set(
                    "__shrike_phone_active",
                    Function::new(ctx.clone(), move || -> String {
                        active.active().unwrap_or_default()
                    })?,
                )?;
            }
            {
                let glass = phone.clone();
                globals.set(
                    "__shrike_phone_ops",
                    Function::new(ctx.clone(), move || -> f64 {
                        let frame = glass.glass.lock().unwrap_or_else(|e| e.into_inner());
                        frame.cmds.len() as f64
                    })?,
                )?;
            }
            {
                let done = phone.clone();
                globals.set(
                    "__shrike_phone_done",
                    Function::new(ctx.clone(), move |id: String| {
                        done.done(&id);
                    })?,
                )?;
            }
            {
                let close = phone.clone();
                globals.set(
                    "__shrike_phone_close",
                    Function::new(ctx.clone(), move || {
                        close.clear_active();
                    })?,
                )?;
            }
            {
                let taps = phone.clone();
                globals.set(
                    "__shrike_phone_taps",
                    Function::new(ctx.clone(), move |id: String| -> f64 {
                        taps.take_taps(&id) as f64
                    })?,
                )?;
            }
            ctx.eval::<Value, _>(SHIM)?;
            Ok(())
        });
        install.map_err(|e| ExtError::Engine(e.to_string()))?;

        Ok(Self { _rt: rt, ctx, shared })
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
    }

    /// Evaluate an extension bundle. Errors are returned, not thrown.
    pub fn load(&self, name: &str, source: &str) -> Result<(), ExtError> {
        self.begin();
        let result = self.ctx.with(|ctx| {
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
        self.begin();
        let _ = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
            let tick: Function = shrike.get("_tick")?;
            tick.call::<_, ()>((dt,))?;
            drain(&ctx, &self.shared);
            Ok(())
        });
        let (interrupted, mut spans) = {
            let mut s = self.shared.borrow_mut();
            if s.interrupted {
                s.logs
                    .push(format!("extension tick interrupted after {BUDGET_MS} ms"));
            }
            (s.interrupted, std::mem::take(&mut s.spans))
        };
        self.end();
        spans.sort_by_key(|s| (s.depth, s.start_us));
        TickOutcome { spans, interrupted }
    }

    /// Run every `shrike.phone.app` draw callback once. While this runs the
    /// ui ops of the extensions go to the phone display's frame. Returns true
    /// when the call went through.
    pub fn phone_tick(&self) -> bool {
        self.begin();
        let ok = self
            .ctx
            .with(|ctx| -> rquickjs::Result<()> {
                let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
                let tick: Function = shrike.get("_phoneTick")?;
                tick.call::<_, ()>(())?;
                drain(&ctx, &self.shared);
                Ok(())
            })
            .is_ok();
        self.end();
        ok
    }

    /// Lines extensions asked to log.
    pub fn take_logs(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.borrow_mut().logs)
    }

    /// Events extensions emitted (`shrike.emit`), as (name, JSON payload).
    pub fn take_emitted(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.shared.borrow_mut().emitted)
    }

    /// Commands extensions sent (`shrike.command`), as JSON.
    pub fn take_commands(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.borrow_mut().commands)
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
                ctx.eval::<usize, _>("shrike._count()")
            })
            .unwrap_or(0)
    }
}

impl std::fmt::Debug for ExtRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtRuntime").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_test_runtime() -> ExtRuntime {
        ExtRuntime::new(crate::ui::shared(), Arc::new(PhoneShared::new())).unwrap()
    }

    #[test]
    fn loads_and_logs() {
        let ext = new_test_runtime();
        ext.load("hello", r#"shrike.log("hello from QuickJS");"#).unwrap();
        assert_eq!(ext.take_logs(), vec!["hello from QuickJS".to_string()]);
    }

    #[test]
    fn emit_serialises_payload() {
        let ext = new_test_runtime();
        ext.load("e", r#"shrike.emit("shrike.hello", { text: "Hello World" });"#)
            .unwrap();
        let emitted = ext.take_emitted();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].0, "shrike.hello");
        assert_eq!(emitted[0].1, r#"{"text":"Hello World"}"#);
    }

    #[test]
    fn tick_runs_and_collects_commands() {
        let ext = new_test_runtime();
        ext.load(
            "t",
            r#"
            shrike.onTick(function (dt) {
              shrike.log("tick " + dt);
              if (dt > 1.0) shrike.command({ kind: "stand_down" });
            });
            "#,
        )
        .unwrap();
        ext.tick(0.5);
        ext.tick(2.0);
        let logs = ext.take_logs();
        assert_eq!(logs, vec!["tick 0.5".to_string(), "tick 2".to_string()]);
        let cmds = ext.take_commands();
        assert_eq!(cmds.len(), 1);
        assert!(cmds[0].contains("stand_down"));
    }

    #[test]
    fn load_error_is_reported_not_thrown() {
        let ext = new_test_runtime();
        let err = ext.load("bad", "this is not js !!").unwrap_err();
        assert!(matches!(err, ExtError::Load { .. }));
    }

    #[test]
    fn runaway_tick_is_interrupted() {
        let ext = new_test_runtime();
        ext.load(
            "spin",
            r#"shrike.onTick(function () { while (true) {} });"#,
        )
        .unwrap();
        let started = Instant::now();
        ext.tick(0.1);
        assert!(started.elapsed() < Duration::from_secs(2), "tick was not interrupted");
        let logs = ext.take_logs();
        assert!(logs.iter().any(|l| l.contains("interrupted")), "logs: {logs:?}");
    }

    #[test]
    fn tick_records_extension_spans_profiles_and_metrics() {
        let ext = new_test_runtime();
        ext.load(
            "probe.js",
            r#"
            shrike.onTick(shrike.profile("work", function (dt) {
              shrike.spanBegin("inner");
              var x = 0;
              for (var i = 0; i < 1000; i++) x += i;
              shrike.spanEnd();
              shrike.debug.metric("probe", "frames", 3, "f");
              shrike.debug.note("probe", "hello");
            }));
            "#,
        )
        .unwrap();
        assert_eq!(ext.tick_listeners(), 1);
        let outcome = ext.tick(0.1);
        assert!(!outcome.interrupted);
        let names: Vec<(String, u8)> = outcome
            .spans
            .iter()
            .map(|s| (s.name.clone(), s.depth))
            .collect();
        assert_eq!(
            names,
            vec![
                ("ext:probe.js".to_string(), 0),
                ("work".to_string(), 1),
                ("inner".to_string(), 2),
            ]
        );
        assert!(outcome.spans[0].dur_us >= outcome.spans[1].dur_us);

        let metrics = ext.take_metrics();
        assert_eq!(metrics.len(), 1);
        assert_eq!(metrics[0].section, "probe");
        assert_eq!(metrics[0].name, "frames");
        assert_eq!(metrics[0].value, 3.0);
        assert_eq!(metrics[0].unit, "f");
        assert_eq!(
            ext.take_notes(),
            vec![Note {
                section: "probe".into(),
                text: "hello".into()
            }]
        );
        assert!(ext.take_metrics().is_empty(), "taken metrics are drained");
    }

    #[test]
    fn tick_spans_carry_the_extension_name() {
        let ext = new_test_runtime();
        ext.load("a.js", r#"shrike.onTick(function () {});"#).unwrap();
        ext.load("b.js", r#"shrike.onTick(function () {});"#).unwrap();
        assert_eq!(ext.tick_listeners(), 2);
        let spans = ext.tick(0.1).spans;
        let names: Vec<&str> = spans.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["ext:a.js", "ext:b.js"]);
    }
}
