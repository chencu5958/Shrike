//! Telemetry and the built-in DebugUI overlay panel.
//!
//! Core records one [`TickSample`] per `Engine::tick` (phase timings, spans,
//! interrupts) in a ring buffer, plus a ring of log lines, the extension list
//! and the metrics extensions publish through `shrike.debug`. The panel is
//! drawn by Core itself (Rust, on the overlay) so it keeps working when an
//! extension fails to load or the QuickJS runtime misbehaves.
//!
//! Toggled with F3 (registered by the VISE plugin); F4 cycles the pages:
//! VM, Perf, Flame, Custom.

use crate::ext::BUDGET_MS;
use crate::ui::{
    ALIGN_LEFT, ALIGN_RIGHT, Color, DrawCmd, UiFrame, WEIGHT_BOLD, WEIGHT_REGULAR, WEIGHT_SEMIBOLD,
};
use std::collections::VecDeque;

/// Tick samples kept for the perf chart and the flame view.
pub const HISTORY: usize = 120;
/// Log lines kept for the VM page.
pub const LOG_CAP: usize = 200;
/// A tick at or above this wall time counts as a hitch.
pub const HITCH_US: u32 = 4_000;
/// Notes kept per section on the Custom page.
pub const NOTES_PER_SECTION: usize = 8;
/// Panel pages, in F4 order.
pub const PAGES: &[&str] = &["VM", "Perf", "Flame", "Custom"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub t: f64,
    pub level: LogLevel,
    pub text: String,
}

/// One measured interval of a tick: `start_us` and `dur_us` are microseconds
/// since the tick started; `depth` is the flame-chart row (0 = the whole tick).
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub name: String,
    pub start_us: u32,
    pub dur_us: u32,
    pub depth: u8,
}

/// One tick's timings. The phase times add up to `total_us` (minus the time
/// spent recording telemetry itself).
#[derive(Clone, Debug)]
pub struct TickSample {
    pub seq: u64,
    pub dt: f64,
    pub total_us: u32,
    pub ui_us: u32,
    pub logic_us: u32,
    pub ext_us: u32,
    pub fold_us: u32,
    pub interrupted: bool,
    pub spans: Vec<Span>,
}

/// One extension bundle known to the runtime.
#[derive(Clone, Debug)]
pub struct ExtInfo {
    pub name: String,
    /// From the manifest (`""` when loaded through the raw API).
    pub version: String,
    pub bytes: usize,
    /// `None` = loaded; `Some(message)` = failed to load.
    pub error: Option<String>,
    /// Time spent in this extension's tick callbacks during the last tick.
    pub last_us: u32,
}

/// A number an extension published with `shrike.debug.metric`.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub section: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
}

/// A text row an extension published with `shrike.debug.note`.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub section: String,
    pub text: String,
}

/// What the panel shows; owned by `Engine`, flipped by F3 / F4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugView {
    pub open: bool,
    pub page: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Telemetry {
    pub samples: VecDeque<TickSample>,
    pub logs: VecDeque<LogLine>,
    pub exts: Vec<ExtInfo>,
    pub listeners: usize,
    pub seq: u64,
    pub interrupts: u64,
    pub reloads: u64,
    pub ext_events: u64,
    pub commands: u64,
    pub metrics: Vec<Metric>,
    pub notes: Vec<Note>,
}

impl Telemetry {
    /// Append a log line to the ring (oldest lines are dropped).
    pub fn log(&mut self, t: f64, level: LogLevel, text: impl Into<String>) {
        self.logs.push_back(LogLine {
            t,
            level,
            text: text.into(),
        });
        while self.logs.len() > LOG_CAP {
            self.logs.pop_front();
        }
    }

    /// Record a loaded (or failed) extension, replacing an earlier entry with
    /// the same name.
    pub fn set_extension(&mut self, name: &str, version: &str, bytes: usize, error: Option<String>) {
        let info = ExtInfo {
            name: name.to_string(),
            version: version.to_string(),
            bytes,
            error,
            last_us: 0,
        };
        match self.exts.iter_mut().find(|e| e.name == name) {
            Some(slot) => *slot = info,
            None => self.exts.push(info),
        }
    }

    /// Forget the extension list (a fresh QuickJS runtime was built).
    pub fn clear_extensions(&mut self) {
        self.exts.clear();
        self.listeners = 0;
    }

    /// Append a tick sample, keeping [`HISTORY`] of them, and fold the
    /// per-extension `ext:<name>` spans into [`ExtInfo::last_us`].
    pub fn record(&mut self, mut sample: TickSample) {
        self.seq += 1;
        sample.seq = self.seq;
        for e in &mut self.exts {
            e.last_us = 0;
        }
        for span in &sample.spans {
            if let Some(name) = span.name.strip_prefix("ext:") {
                if let Some(e) = self.exts.iter_mut().find(|e| e.name == name) {
                    e.last_us = e.last_us.saturating_add(span.dur_us);
                }
            }
        }
        if sample.interrupted {
            self.interrupts += 1;
        }
        self.samples.push_back(sample);
        while self.samples.len() > HISTORY {
            self.samples.pop_front();
        }
    }

    /// Insert or replace a metric by `(section, name)`.
    pub fn upsert_metric(&mut self, metric: Metric) {
        match self
            .metrics
            .iter_mut()
            .find(|m| m.section == metric.section && m.name == metric.name)
        {
            Some(slot) => *slot = metric,
            None => self.metrics.push(metric),
        }
    }

    /// Append a note; at most [`NOTES_PER_SECTION`] are kept per section.
    pub fn push_note(&mut self, note: Note) {
        let count = self.notes.iter().filter(|n| n.section == note.section).count();
        if count >= NOTES_PER_SECTION {
            if let Some(idx) = self.notes.iter().position(|n| n.section == note.section) {
                self.notes.remove(idx);
            }
        }
        self.notes.push(note);
    }

    /// Average wall time of the recorded ticks, in microseconds.
    pub fn avg_us(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let sum: u64 = self.samples.iter().map(|s| s.total_us as u64).sum();
        sum as f32 / self.samples.len() as f32
    }

    /// Longest recorded tick, in microseconds.
    pub fn max_us(&self) -> u32 {
        self.samples.iter().map(|s| s.total_us).max().unwrap_or(0)
    }

    /// Recorded ticks at or above [`HITCH_US`].
    pub fn hitches(&self) -> usize {
        self.samples.iter().filter(|s| s.total_us >= HITCH_US).count()
    }
}

// ---------------------------------------------------------------------------
// Panel drawing
// ---------------------------------------------------------------------------

const X: f32 = 24.0;
const Y: f32 = 24.0;
const W: f32 = 560.0;
const H: f32 = 470.0;
const PAD: f32 = 18.0;
const LINE: f32 = 19.0;

const CARD: Color = Color::rgba(0.05, 0.07, 0.10, 0.92);
const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
const MUTED: Color = Color::rgba(0.55, 0.60, 0.70, 1.0);
const AMBER: Color = Color::rgba(1.0, 0.72, 0.25, 1.0);
const GREEN: Color = Color::rgba(0.20, 0.85, 0.45, 1.0);
const RED: Color = Color::rgba(0.95, 0.33, 0.33, 1.0);
const BLUE: Color = Color::rgba(0.35, 0.65, 1.0, 1.0);
const EXT_BAR: Color = Color::rgba(0.22, 0.45, 0.80, 1.0);
const VIOLET: Color = Color::rgba(0.65, 0.50, 1.0, 1.0);
const RULE: Color = Color::rgba(0.22, 0.26, 0.34, 1.0);
const CHART_BG: Color = Color::rgba(0.09, 0.11, 0.16, 1.0);
const DIM: Color = Color::rgba(0.30, 0.34, 0.44, 1.0);
const INK: Color = Color::rgba(0.03, 0.04, 0.06, 1.0);

/// Draw the DebugUI panel into `frame` (no-op when the viewport is unknown).
///
/// The panel is laid out for a 560 x 470 box at the top-left. When the viewport
/// is too small to hold that box plus margins, every command the panel emitted
/// is scaled down about its top-left corner so it still fits (it is never
/// enlarged).
pub fn draw(frame: &mut UiFrame, t: &Telemetry, view: &DebugView) {
    let (vw, vh) = (frame.width, frame.height);
    if vw <= 0.0 || vh <= 0.0 {
        return;
    }
    let first = frame.cmds.len();
    draw_panel(frame, t, view);
    let k = ((vw - 2.0 * X) / W).min((vh - 2.0 * Y) / H).min(1.0);
    if k < 0.999 {
        scale_cmds(&mut frame.cmds[first..], k);
    }
}

/// Scale panel commands by `k` about the panel's top-left corner `(X, Y)`.
fn scale_cmds(cmds: &mut [DrawCmd], k: f32) {
    let map_x = |x: f32| X + (x - X) * k;
    let map_y = |y: f32| Y + (y - Y) * k;
    for cmd in cmds {
        match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                rounding,
                ..
            } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *w *= k;
                *h *= k;
                *rounding *= k;
            }
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                rounding,
                thickness,
                ..
            } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *w *= k;
                *h *= k;
                *rounding *= k;
                *thickness *= k;
            }
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                thickness,
                ..
            } => {
                *x1 = map_x(*x1);
                *y1 = map_y(*y1);
                *x2 = map_x(*x2);
                *y2 = map_y(*y2);
                *thickness *= k;
            }
            DrawCmd::GradientRect { x, y, w, h, .. } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *w *= k;
                *h *= k;
            }
            DrawCmd::Text {
                x,
                y,
                size_px,
                max_width,
                ..
            } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *size_px *= k;
                *max_width *= k;
            }
            DrawCmd::PushClip { x, y, w, h } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *w *= k;
                *h *= k;
            }
            DrawCmd::PopClip => {}
            DrawCmd::Image { x, y, w, h, .. } => {
                *x = map_x(*x);
                *y = map_y(*y);
                *w *= k;
                *h *= k;
            }
        }
    }
}

fn draw_panel(frame: &mut UiFrame, t: &Telemetry, view: &DebugView) {
    frame.rect(X, Y, W, H, CARD, 10.0);
    frame.rect(X, Y, 4.0, H, AMBER, 2.0);
    frame.text(X + PAD, Y + 12.0, "Shrike Debug", 17.0, WHITE, ALIGN_LEFT, WEIGHT_BOLD);
    frame.text(
        X + W - PAD,
        Y + 16.0,
        "F3 hide · F4 page",
        12.0,
        MUTED,
        ALIGN_RIGHT,
        WEIGHT_REGULAR,
    );

    let page = view.page % PAGES.len();
    let mut tx = X + PAD;
    for (i, name) in PAGES.iter().enumerate() {
        let active = i == page;
        let color = if active { AMBER } else { MUTED };
        let weight = if active { WEIGHT_SEMIBOLD } else { WEIGHT_REGULAR };
        frame.text(tx, Y + 42.0, *name, 13.0, color, ALIGN_LEFT, weight);
        if active {
            frame.rect(tx, Y + 60.0, 34.0, 2.0, AMBER, 1.0);
        }
        tx += 74.0;
    }
    frame.line(X + PAD, Y + 64.0, X + W - PAD, Y + 64.0, RULE, 1.0);

    let bx = X + PAD;
    let by = Y + 76.0;
    let bw = W - 2.0 * PAD;
    match page {
        0 => page_vm(frame, t, bx, by, bw),
        1 => page_perf(frame, t, bx, by, bw),
        2 => page_flame(frame, t, bx, by, bw),
        _ => page_custom(frame, t, bx, by, bw),
    }
}

fn page_vm(frame: &mut UiFrame, t: &Telemetry, x: f32, y0: f32, w: f32) {
    let mut y = y0;
    frame.text(x, y, "QUICKJS RUNTIME", 12.0, AMBER, ALIGN_LEFT, WEIGHT_SEMIBOLD);
    y += 18.0;
    frame.text_max(
        x,
        y,
        format!(
            "{} extension(s) · {} tick listener(s) · {} ms budget",
            t.exts.len(),
            t.listeners,
            BUDGET_MS
        ),
        13.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
        w,
    );
    y += 22.0;

    if t.exts.is_empty() {
        frame.text(x, y, "no extensions loaded", 13.0, MUTED, ALIGN_LEFT, WEIGHT_REGULAR);
        y += LINE;
    } else {
        frame.text(x, y, "EXTENSION", 11.0, MUTED, ALIGN_LEFT, WEIGHT_REGULAR);
        frame.text(x + 230.0, y, "STATE", 11.0, MUTED, ALIGN_LEFT, WEIGHT_REGULAR);
        frame.text(x + w, y, "TICK", 11.0, MUTED, ALIGN_RIGHT, WEIGHT_REGULAR);
        y += 16.0;
        for ext in t.exts.iter().take(9) {
            let (state, color) = match &ext.error {
                None => ("loaded", GREEN),
                Some(_) => ("failed", RED),
            };
            let label = if ext.version.is_empty() {
                ext.name.clone()
            } else {
                format!("{} {}", ext.name, ext.version)
            };
            frame.text_max(x, y, label, 13.0, WHITE, ALIGN_LEFT, WEIGHT_REGULAR, 200.0);
            frame.text(x + 230.0, y, state, 13.0, color, ALIGN_LEFT, WEIGHT_REGULAR);
            let tick_color = if ext.last_us > 2_000 { RED } else { WHITE };
            frame.text(
                x + w,
                y,
                format!("{} us", ext.last_us),
                13.0,
                tick_color,
                ALIGN_RIGHT,
                WEIGHT_REGULAR,
            );
            y += LINE;
            if let Some(err) = &ext.error {
                frame.text_max(
                    x + 12.0,
                    y,
                    err.clone(),
                    12.0,
                    RED,
                    ALIGN_LEFT,
                    WEIGHT_REGULAR,
                    w - 12.0,
                );
                y += 17.0;
            }
        }
        if t.exts.len() > 9 {
            frame.text(
                x,
                y,
                format!("+{} more", t.exts.len() - 9),
                12.0,
                MUTED,
                ALIGN_LEFT,
                WEIGHT_REGULAR,
            );
            y += 17.0;
        }
    }

    y += 8.0;
    frame.text(x, y, "CORE", 12.0, AMBER, ALIGN_LEFT, WEIGHT_SEMIBOLD);
    y += 18.0;
    frame.text(
        x,
        y,
        format!(
            "ticks {} · interrupts {} · reloads {}",
            t.seq, t.interrupts, t.reloads
        ),
        13.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
    );
    y += LINE;
    frame.text(
        x,
        y,
        format!(
            "ext events {} · commands {} · log lines {}",
            t.ext_events,
            t.commands,
            t.logs.len()
        ),
        13.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
    );
    y += LINE + 8.0;

    frame.text(x, y, "LOG", 12.0, AMBER, ALIGN_LEFT, WEIGHT_SEMIBOLD);
    y += 18.0;
    let max_lines = ((Y + H - 16.0 - y) / 16.0).max(0.0) as usize;
    if t.logs.is_empty() {
        frame.text(x, y, "no log lines yet", 12.0, MUTED, ALIGN_LEFT, WEIGHT_REGULAR);
    }
    for line in t.logs.iter().rev().take(max_lines).collect::<Vec<_>>().into_iter().rev() {
        let color = match line.level {
            LogLevel::Info => WHITE,
            LogLevel::Warn => AMBER,
            LogLevel::Error => RED,
        };
        frame.text_max(
            x,
            y,
            format!("[{:.1}] {}", line.t, line.text),
            12.0,
            color,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
        y += 16.0;
    }
}

fn page_perf(frame: &mut UiFrame, t: &Telemetry, x: f32, y0: f32, w: f32) {
    let n = t.samples.len();
    let last = t.samples.back();
    let avg = t.avg_us();
    let max = t.max_us();
    let dt = last.map(|s| s.dt).unwrap_or(0.0);
    let last_us = last.map(|s| s.total_us).unwrap_or(0);

    let mut y = y0;
    frame.text(
        x,
        y,
        "CORE PERFORMANCE",
        12.0,
        AMBER,
        ALIGN_LEFT,
        WEIGHT_SEMIBOLD,
    );
    y += 18.0;
    frame.text_max(
        x,
        y,
        format!(
            "tick  last {:.2} ms · avg {:.2} ms · max {:.2} ms · {} sample(s)",
            last_us as f32 / 1000.0,
            avg / 1000.0,
            max as f32 / 1000.0,
            n
        ),
        13.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
        w,
    );
    y += LINE;
    frame.text_max(
        x,
        y,
        format!(
            "dt {:.3} s · hitches ≥{} ms: {} · interrupts {} · reloads {}",
            dt,
            HITCH_US / 1000,
            t.hitches(),
            t.interrupts,
            t.reloads
        ),
        13.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
        w,
    );
    y += LINE + 8.0;

    let ch = 150.0;
    let cy = y;
    frame.rect(x, cy, w, ch, CHART_BG, 4.0);
    let scale = max.max(2_000) as f32;
    let bar_w = w / HISTORY as f32;
    for (i, s) in t.samples.iter().enumerate() {
        let bx = x + i as f32 * bar_w;
        let bh = (s.total_us as f32 / scale * ch).max(1.0);
        let color = if s.total_us >= HITCH_US {
            RED
        } else if s.total_us >= 1_000 {
            AMBER
        } else {
            GREEN
        };
        frame.rect(bx, cy + ch - bh, (bar_w - 0.5).max(1.0), bh, color, 0.0);
    }
    y = cy + ch + 10.0;
    frame.text(
        x,
        y,
        "each bar = one tick · green < 1 ms · amber < 4 ms · red ≥ 4 ms",
        11.0,
        MUTED,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
    );
    y += 20.0;

    if let Some(worst) = t.samples.iter().max_by_key(|s| s.total_us) {
        frame.text_max(
            x,
            y,
            format!(
                "worst #{:.0} {:.2} ms  ui {:.2} · logic {:.2} · ext {:.2} · fold {:.2}",
                worst.seq,
                worst.total_us as f32 / 1000.0,
                worst.ui_us as f32 / 1000.0,
                worst.logic_us as f32 / 1000.0,
                worst.ext_us as f32 / 1000.0,
                worst.fold_us as f32 / 1000.0
            ),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
        y += 20.0;
    }
    if let Some(last) = last {
        frame.text_max(
            x,
            y,
            format!(
                "last  #{:.0}  ui {:.2} · logic {:.2} · ext {:.2} · fold {:.2}",
                last.seq,
                last.ui_us as f32 / 1000.0,
                last.logic_us as f32 / 1000.0,
                last.ext_us as f32 / 1000.0,
                last.fold_us as f32 / 1000.0
            ),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
    }
}

fn span_color(name: &str, depth: u8) -> Color {
    if depth == 0 {
        DIM
    } else if name == "ext.tick" {
        EXT_BAR
    } else if name.starts_with("ext:") {
        BLUE
    } else if name == "debug" {
        VIOLET
    } else {
        AMBER
    }
}

fn page_flame(frame: &mut UiFrame, t: &Telemetry, x: f32, y0: f32, w: f32) {
    let Some(sample) = t.samples.back() else {
        frame.text(
            x,
            y0,
            "no ticks recorded yet",
            13.0,
            MUTED,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
        );
        return;
    };
    let mut y = y0;
    frame.text(
        x,
        y,
        "LAST TICK · FLAME",
        12.0,
        AMBER,
        ALIGN_LEFT,
        WEIGHT_SEMIBOLD,
    );
    y += 18.0;
    frame.text_max(
        x,
        y,
        format!(
            "tick #{} · {:.2} ms · {} span(s) · row = depth · wider = longer",
            sample.seq,
            sample.total_us as f32 / 1000.0,
            sample.spans.len()
        ),
        12.0,
        WHITE,
        ALIGN_LEFT,
        WEIGHT_REGULAR,
        w,
    );
    y += 20.0;

    let ch = 8.0 * 19.0 + 6.0;
    let cy = y;
    frame.rect(x, cy, w, ch, CHART_BG, 4.0);
    let scale = sample.total_us.max(100) as f32;
    let px_per_us = w / scale;
    let row_h = 19.0;
    for sp in &sample.spans {
        if sp.depth >= 8 {
            continue;
        }
        let bx = x + sp.start_us as f32 * px_per_us;
        let bw = ((sp.dur_us as f32) * px_per_us).max(1.5);
        let by = cy + sp.depth as f32 * row_h + 1.0;
        frame.rect(bx, by, bw, row_h - 3.0, span_color(&sp.name, sp.depth), 2.0);
        if bw > 76.0 {
            frame.text_max(
                bx + 4.0,
                by + 2.0,
                format!("{} {:.0}us", sp.name, sp.dur_us),
                11.0,
                INK,
                ALIGN_LEFT,
                WEIGHT_SEMIBOLD,
                bw - 8.0,
            );
        }
    }
    y = cy + ch + 10.0;

    for sp in sample.spans.iter().take(11) {
        let indent = "  ".repeat(sp.depth as usize);
        let color = span_color(&sp.name, sp.depth);
        frame.text_max(
            x,
            y,
            format!("{indent}{}  {:.0} us", sp.name, sp.dur_us),
            12.0,
            if sp.depth == 0 { WHITE } else { color },
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w - 70.0,
        );
        frame.text(
            x + w,
            y,
            format!("{:.1}%", sp.dur_us as f32 * 100.0 / scale),
            12.0,
            MUTED,
            ALIGN_RIGHT,
            WEIGHT_REGULAR,
        );
        y += 16.0;
    }
}

fn format_value(m: &Metric) -> String {
    let number = if m.value.fract() == 0.0 && m.value.abs() < 1e12 {
        format!("{:.0}", m.value)
    } else {
        format!("{:.2}", m.value)
    };
    if m.unit.is_empty() {
        number
    } else {
        format!("{number} {}", m.unit)
    }
}

fn page_custom(frame: &mut UiFrame, t: &Telemetry, x: f32, y0: f32, w: f32) {
    if t.metrics.is_empty() && t.notes.is_empty() {
        frame.text(
            x,
            y0,
            "no custom metrics from extensions",
            13.0,
            MUTED,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
        );
        frame.text_max(
            x,
            y0 + 22.0,
            "extensions publish with shrike.debug.metric(section, name, value, unit) and shrike.debug.note(section, text)",
            12.0,
            MUTED,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
        return;
    }
    let bottom = Y + H - 24.0;
    let mut y = y0;
    let mut section: Option<&str> = None;
    for m in &t.metrics {
        if section != Some(m.section.as_str()) {
            if section.is_some() {
                y += 6.0;
            }
            section = Some(&m.section);
            frame.text(
                x,
                y,
                m.section.to_uppercase(),
                12.0,
                AMBER,
                ALIGN_LEFT,
                WEIGHT_SEMIBOLD,
            );
            y += 18.0;
        }
        if y > bottom {
            return;
        }
        frame.text_max(
            x + 8.0,
            y,
            m.name.clone(),
            13.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            280.0,
        );
        frame.text(
            x + w,
            y,
            format_value(m),
            13.0,
            GREEN,
            ALIGN_RIGHT,
            WEIGHT_REGULAR,
        );
        y += LINE;
    }
    if !t.notes.is_empty() {
        if y > bottom - 20.0 {
            return;
        }
        y += 6.0;
        frame.text(x, y, "NOTES", 12.0, AMBER, ALIGN_LEFT, WEIGHT_SEMIBOLD);
        y += 18.0;
        let mut note_section: Option<&str> = None;
        for n in &t.notes {
            if y > bottom {
                break;
            }
            let prefix = if note_section == Some(n.section.as_str()) {
                String::new()
            } else {
                note_section = Some(&n.section);
                format!("{}: ", n.section)
            };
            frame.text_max(
                x + 8.0,
                y,
                format!("{prefix}{}", n.text),
                12.0,
                WHITE,
                ALIGN_LEFT,
                WEIGHT_REGULAR,
                w - 8.0,
            );
            y += 17.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> UiFrame {
        UiFrame {
            width: 1920.0,
            height: 1080.0,
            ..Default::default()
        }
    }

    fn texts(f: &UiFrame) -> Vec<String> {
        f.cmds
            .iter()
            .filter_map(|c| match c {
                crate::ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn sample(seq: u64, total_us: u32, spans: Vec<Span>) -> TickSample {
        TickSample {
            seq,
            dt: 0.083,
            total_us,
            ui_us: total_us / 4,
            logic_us: total_us / 4,
            ext_us: total_us / 4,
            fold_us: total_us / 4,
            interrupted: false,
            spans,
        }
    }

    fn telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.set_extension("phone.js", "0.1.0", 1048, None);
        t.set_extension("bad.js", "", 120, Some("SyntaxError: unexpected token".to_string()));
        t.listeners = 2;
        t.log(1.5, LogLevel::Info, "extension phone.js loaded");
        t.log(2.0, LogLevel::Error, "ext: tick error: boom");
        t
    }

    #[test]
    fn panel_draws_header_and_tabs_on_every_page() {
        let t = telemetry();
        for page in 0..PAGES.len() {
            let mut f = frame();
            draw(&mut f, &t, &DebugView { open: true, page });
            let ts = texts(&f);
            assert!(ts.iter().any(|s| s == "Shrike Debug"), "page {page}: {ts:?}");
            for name in PAGES {
                assert!(ts.iter().any(|s| s == name), "tab {name} missing on page {page}");
            }
        }
    }

    #[test]
    fn panel_shrinks_to_fit_a_small_viewport() {
        let mut f = UiFrame {
            width: 400.0,
            height: 300.0,
            ..Default::default()
        };
        draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
        let DrawCmd::Rect { x, y, w, h, .. } = &f.cmds[0] else {
            panic!("expected the card rect first");
        };
        assert!(*x >= X && *y >= Y);
        assert!(*x + *w <= 400.0 - X + 0.01, "card {x} + {w} overflows the viewport");
        assert!(*y + *h <= 300.0 - Y + 0.01, "card {y} + {h} overflows the viewport");
        assert!(*w < W && *h < H);
        // Text is scaled with the box.
        assert!(
            texts(&f)
                .iter()
                .any(|s| s == "Shrike Debug"),
            "panel content must still be drawn"
        );
        for cmd in &f.cmds {
            if let DrawCmd::Text { size_px, .. } = cmd {
                assert!(*size_px <= 17.0);
            }
        }

        // A viewport that fits shows the panel at its natural size.
        let mut big = frame();
        draw(&mut big, &telemetry(), &DebugView { open: true, page: 0 });
        let DrawCmd::Rect { w, .. } = &big.cmds[0] else {
            panic!("expected the card rect first");
        };
        assert_eq!(*w, W);
    }

    #[test]
    fn panel_skips_when_viewport_is_unknown() {
        let mut f = UiFrame::default();
        draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
        assert!(f.cmds.is_empty());
    }

    #[test]
    fn vm_page_lists_extensions_state_and_log_tail() {
        let mut f = frame();
        draw(&mut f, &telemetry(), &DebugView { open: true, page: 0 });
        let ts = texts(&f);
        assert!(ts.iter().any(|s| s == "phone.js 0.1.0"), "{ts:?}");
        assert!(ts.iter().any(|s| s == "loaded"), "{ts:?}");
        assert!(ts.iter().any(|s| s == "failed"), "{ts:?}");
        assert!(
            ts.iter().any(|s| s.contains("2 extension(s) · 2 tick listener(s) · 50 ms budget")),
            "{ts:?}"
        );
        assert!(
            ts.iter().any(|s| s.contains("SyntaxError")),
            "error message should be shown: {ts:?}"
        );
        assert!(ts.iter().any(|s| s.contains("tick error: boom")), "{ts:?}");
    }

    #[test]
    fn perf_page_draws_one_bar_per_sample_and_reports_worst() {
        let mut t = telemetry();
        t.record(sample(0, 400, Vec::new()));
        t.record(sample(0, 9_000, Vec::new()));
        t.record(sample(0, 600, Vec::new()));
        let mut f = frame();
        draw(&mut f, &t, &DebugView { open: true, page: 1 });
        let ts = texts(&f);
        assert!(
            ts.iter().any(|s| s.contains("last 0.60 ms · avg 3.33 ms · max 9.00 ms · 3 sample(s)")),
            "{ts:?}"
        );
        assert!(
            ts.iter().any(|s| s.contains("hitches ≥4 ms: 1")),
            "{ts:?}"
        );
        assert!(ts.iter().any(|s| s.contains("worst #2 9.00 ms")), "{ts:?}");
        // 3 bars after the chart background rect.
        let bars = f
            .cmds
            .iter()
            .filter(|c| matches!(c, crate::ui::DrawCmd::Rect { rounding, .. } if *rounding == 0.0))
            .count();
        assert_eq!(bars, 3, "expected one bar per recorded tick");
    }

    #[test]
    fn flame_page_draws_rows_by_depth() {
        let mut t = telemetry();
        t.record(sample(
            0,
            1_000,
            vec![
                Span { name: "tick".into(), start_us: 0, dur_us: 1_000, depth: 0 },
                Span { name: "ext.tick".into(), start_us: 500, dur_us: 400, depth: 1 },
                Span { name: "ext:phone.js".into(), start_us: 500, dur_us: 300, depth: 2 },
                Span { name: "render".into(), start_us: 520, dur_us: 120, depth: 3 },
            ],
        ));
        let mut f = frame();
        draw(&mut f, &t, &DebugView { open: true, page: 2 });
        let ts = texts(&f);
        assert!(ts.iter().any(|s| s.contains("tick #1")), "{ts:?}");
        assert!(ts.iter().any(|s| s.contains("ext:phone.js")), "{ts:?}");
        assert!(ts.iter().any(|s| s.contains("render")), "{ts:?}");
        // The flame bars: rects inside the chart, one per span.
        let bars = f
            .cmds
            .iter()
            .filter(|c| matches!(c, crate::ui::DrawCmd::Rect { rounding, h, .. } if *rounding == 2.0 && *h == 16.0))
            .count();
        assert_eq!(bars, 4);
    }

    #[test]
    fn custom_page_lists_metrics_grouped_by_section_and_notes() {
        let mut t = telemetry();
        t.upsert_metric(Metric {
            section: "probe".into(),
            name: "frames".into(),
            value: 12.0,
            unit: "".into(),
        });
        t.upsert_metric(Metric {
            section: "probe".into(),
            name: "work".into(),
            value: 1.5,
            unit: "ms".into(),
        });
        t.push_note(Note {
            section: "probe".into(),
            text: "tick ok".into(),
        });
        let mut f = frame();
        draw(&mut f, &t, &DebugView { open: true, page: 3 });
        let ts = texts(&f);
        assert!(ts.iter().any(|s| s == "PROBE"), "{ts:?}");
        assert!(ts.iter().any(|s| s == "frames"), "{ts:?}");
        assert!(ts.iter().any(|s| s == "12"), "{ts:?}");
        assert!(ts.iter().any(|s| s == "1.50 ms"), "{ts:?}");
        assert!(ts.iter().any(|s| s.contains("probe: tick ok")), "{ts:?}");

        let mut empty = frame();
        draw(&mut empty, &telemetry(), &DebugView { open: true, page: 3 });
        assert!(texts(&empty).iter().any(|s| s.contains("no custom metrics")));
    }

    #[test]
    fn upsert_replaces_and_notes_are_capped_per_section() {
        let mut t = Telemetry::default();
        t.upsert_metric(Metric { section: "a".into(), name: "x".into(), value: 1.0, unit: "".into() });
        t.upsert_metric(Metric { section: "a".into(), name: "x".into(), value: 2.0, unit: "".into() });
        assert_eq!(t.metrics.len(), 1);
        assert_eq!(t.metrics[0].value, 2.0);
        for i in 0..NOTES_PER_SECTION + 3 {
            t.push_note(Note { section: "a".into(), text: format!("n{i}") });
        }
        assert_eq!(t.notes.len(), NOTES_PER_SECTION);
        assert_eq!(t.notes[0].text, "n3");
    }

    #[test]
    fn record_keeps_a_bounded_history_and_attributes_ext_spans() {
        let mut t = telemetry();
        for i in 0..HISTORY + 10 {
            t.record(sample(
                i as u64,
                500,
                vec![
                    Span { name: "ext:phone.js".into(), start_us: 100, dur_us: 70, depth: 2 },
                    Span { name: "ext:phone.js".into(), start_us: 200, dur_us: 30, depth: 2 },
                ],
            ));
        }
        assert_eq!(t.samples.len(), HISTORY);
        assert_eq!(t.samples.front().unwrap().seq, 11);
        assert_eq!(t.samples.back().unwrap().seq, HISTORY as u64 + 10);
        let phone = t.exts.iter().find(|e| e.name == "phone.js").unwrap();
        assert_eq!(phone.last_us, 100);
    }
}
