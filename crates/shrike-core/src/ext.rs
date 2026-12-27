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
//! shrike.phone.open();      // true while the phone app is open
//! shrike.toast("saved");    // bottom-right toast ("info" | "success" | "warning" | "error")
//! ```
//!
//! Every entry into JS (load, tick) runs under a wall-clock budget: a runaway
//! extension is interrupted and logged instead of freezing the game tick.

use crate::ui::{Color, SharedUi};
use rquickjs::{Context, Function, Runtime, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    deadline: Option<Instant>,
    interrupted: bool,
}

const SHIM: &str = r#"
var shrike = (function () {
  var ticks = [];
  return {
    log: function (m) { __shrike_log(String(m)); },
    emit: function (n, p) { __shrike_emit(String(n), JSON.stringify(p === undefined ? null : p)); },
    command: function (c) { __shrike_command(JSON.stringify(c)); },
    toast: function (m, kind) {
      __shrike_toast(String(m), (kind === undefined || kind === null) ? "" : String(kind));
    },
    onTick: function (f) { ticks.push(f); },
    ui: {
      rect: function (x, y, w, h, r, g, b, a, rounding) {
        __shrike_ui_rect([x, y, w, h, r, g, b, a, rounding || 0]);
      },
      text: function (x, y, t, size, r, g, b, a, align, weight) {
        __shrike_ui_text([x, y, size, r, g, b, a, align || 0, weight || 0], String(t));
      },
      viewport: function () { return __shrike_ui_viewport(); }
    },
    phone: {
      open: function () { return __shrike_phone_open(); }
    },
    _tick: function (dt) {
      for (var i = 0; i < ticks.length; i++) {
        try { ticks[i](dt); } catch (e) { __shrike_log("tick error: " + e); }
      }
    }
  };
})();
"#;

/// A QuickJS runtime holding all loaded extensions.
pub struct ExtRuntime {
    _rt: Runtime,
    ctx: Context,
    shared: Rc<RefCell<Shared>>,
}

impl ExtRuntime {
    pub fn new(ui: SharedUi, phone_open: Arc<AtomicBool>) -> Result<Self, ExtError> {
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
                let ui = ui.clone();
                globals.set(
                    "__shrike_ui_rect",
                    Function::new(ctx.clone(), move |v: Vec<f64>| {
                        if v.len() < 8 {
                            return;
                        }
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
                globals.set(
                    "__shrike_ui_text",
                    Function::new(ctx.clone(), move |v: Vec<f64>, text: String| {
                        if v.len() < 7 {
                            return;
                        }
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
                globals.set(
                    "__shrike_ui_viewport",
                    Function::new(ctx.clone(), move || -> Vec<f64> {
                        let frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                        vec![frame.width as f64, frame.height as f64]
                    })?,
                )?;
            }
            {
                let open = phone_open.clone();
                globals.set(
                    "__shrike_phone_open",
                    Function::new(ctx.clone(), move || -> bool {
                        open.load(Ordering::SeqCst)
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
        s.deadline = Some(Instant::now() + Duration::from_millis(BUDGET_MS));
    }

    fn end(&self) {
        let mut s = self.shared.borrow_mut();
        s.deadline = None;
    }

    /// Evaluate an extension bundle. Errors are returned, not thrown.
    pub fn load(&self, name: &str, source: &str) -> Result<(), ExtError> {
        self.begin();
        let result = self
            .ctx
            .with(|ctx| ctx.eval::<Value, _>(source).map(|_| ()));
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

    /// Run every registered `onTick` callback once.
    pub fn tick(&self, dt: f64) {
        self.begin();
        let _ = self.ctx.with(|ctx| -> rquickjs::Result<()> {
            let shrike: rquickjs::Object = ctx.globals().get("shrike")?;
            let tick: Function = shrike.get("_tick")?;
            tick.call::<_, ()>((dt,))?;
            Ok(())
        });
        if self.shared.borrow().interrupted {
            self.shared
                .borrow_mut()
                .logs
                .push(format!("extension tick interrupted after {BUDGET_MS} ms"));
        }
        self.end();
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

    /// Number of live extensions that registered at least one tick callback.
    pub fn tick_listeners(&self) -> usize {
        self.ctx
            .with(|ctx| -> rquickjs::Result<usize> {
                ctx.eval::<usize, _>("shrike._tick ? shrike._tick.length : 0")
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
        ExtRuntime::new(
            crate::ui::shared(),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap()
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
}
