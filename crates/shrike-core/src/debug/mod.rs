//! Telemetry and the built-in DebugUI overlay panel.
//!
//! Core records one [`TickSample`] per `Engine::tick` (phase timings, spans,
//! interrupts) in a ring buffer, plus a ring of log lines, the extension list
//! and the metrics extensions publish through `shrike.debug`. The panel is
//! drawn by Core itself (Rust, on the overlay) so it keeps working when an
//! extension fails to load or the QuickJS runtime misbehaves.
//!
//! Toggled with F3 (registered by the host adapter); F4 cycles the pages:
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
///
/// `host_us` is not a phase of its own: it is the part of `ui`, `logic` and
/// `apps` spent inside calls to the host (the game), measured around each
/// call, and overlaps those phases.
///
/// `frame_us` is the time of the host adapter's own work after the tick
/// (phone display, overlay, ...), reported with [`Telemetry::push_frame_span`];
/// it starts at `total_us` on the same clock.
#[derive(Clone, Debug)]
pub struct TickSample {
    pub seq: u64,
    pub dt: f64,
    pub total_us: u32,
    pub ui_us: u32,
    pub logic_us: u32,
    /// Phone apps: tile registration and launches (`poll_phone_apps`) and
    /// input the dev page sent.
    pub apps_us: u32,
    /// SRK modules ticked while their app screen is up.
    pub srk_us: u32,
    pub ext_us: u32,
    /// `shrike.host.openUrl`: launching the browser (after the callbacks).
    pub open_us: u32,
    pub fold_us: u32,
    /// Core's own state topics and the extensions folder check.
    pub sync_us: u32,
    /// Host (game) calls made during the tick, anywhere in it.
    pub host_us: u32,
    /// Host adapter work after the tick, see [`Telemetry::push_frame_span`].
    pub frame_us: u32,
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
    /// True once the extension failed too many times in a row: its tick and
    /// draw callbacks are skipped until it is loaded again (`DEGRADE_AFTER`).
    pub degraded: bool,
    /// Time spent in this extension's tick and phone draw callbacks during
    /// the last tick.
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
            degraded: false,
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

    /// Report a phase of the host adapter's own work for the last tick (the
    /// phone display, the overlay, ...): a span `start_us` after the tick
    /// ended, lasting `dur_us`, on the same clock; `depth` is the flame row
    /// (1 = a top-level phase, deeper = inside one). Not reported when no
    /// tick has been recorded yet.
    pub fn push_frame_span(&mut self, name: &str, start_us: u32, dur_us: u32, depth: u8) {
        let Some(sample) = self.samples.back_mut() else {
            return;
        };
        sample.spans.push(Span {
            name: name.to_string(),
            start_us: sample.total_us.saturating_add(start_us),
            dur_us,
            depth,
        });
        // Nested spans (inside a top-level phase, e.g. a worker-thread
        // raster or an upload) do not extend the frame: the adapter's own
        // wall time is what the top-level phases took.
        if depth <= 1 {
            sample.frame_us = sample.frame_us.max(start_us.saturating_add(dur_us));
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

    /// Mark which loaded extensions are degraded (skipped by the runtime);
    /// every extension not in `degraded` is cleared.
    pub fn set_degraded(&mut self, degraded: &[String]) {
        for e in &mut self.exts {
            e.degraded = degraded.iter().any(|n| n == &e.name);
        }
    }
}

/// The telemetry as the dev page sees it (the `debug` SSE event): everything
/// the Rust DebugUI panel draws, so the browser can show the same VM / Perf /
/// Flame / Custom pages on its own. `view` is the DebugUI state (F3 / F4).
pub fn snapshot_json(t: &Telemetry, view: &DebugView) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str(&format!(
        "{{\"open\":{},\"page\":{},\"pages\":[",
        view.open,
        view.page % PAGES.len().max(1)
    ));
    for (i, name) in PAGES.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_str(name));
    }
    out.push_str(&format!(
        "],\"budget_ms\":{BUDGET_MS},\"history\":{HISTORY},\"hitch_us\":{HITCH_US},\"notes_cap\":{NOTES_PER_SECTION},"
    ));
    out.push_str(&format!(
        "\"seq\":{},\"listeners\":{},\"interrupts\":{},\"reloads\":{},\"ext_events\":{},\"avg_us\":{:.1},\"max_us\":{},\"hitches\":{},",
        t.seq,
        t.listeners,
        t.interrupts,
        t.reloads,
        t.ext_events,
        t.avg_us(),
        t.max_us(),
        t.hitches()
    ));
    out.push_str("\"samples\":[");
    for (i, s) in t.samples.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"seq\":{},\"dt\":{:.4},\"total\":{},\"ui\":{},\"logic\":{},\"apps\":{},\"srk\":{},\"ext\":{},\"open\":{},\"fold\":{},\"sync\":{},\"host\":{},\"frame\":{},\"interrupted\":{},\"spans\":[",
            s.seq,
            s.dt,
            s.total_us,
            s.ui_us,
            s.logic_us,
            s.apps_us,
            s.srk_us,
            s.ext_us,
            s.open_us,
            s.fold_us,
            s.sync_us,
            s.host_us,
            s.frame_us,
            s.interrupted
        ));
        for (j, sp) in s.spans.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"name\":{},\"start\":{},\"dur\":{},\"depth\":{}}}",
                json_str(&sp.name),
                sp.start_us,
                sp.dur_us,
                sp.depth
            ));
        }
        out.push_str("]}");
    }
    out.push_str("],\"exts\":[");
    for (i, e) in t.exts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let error = match &e.error {
            Some(err) => json_str(err),
            None => "null".to_string(),
        };
        out.push_str(&format!(
            "{{\"name\":{},\"version\":{},\"bytes\":{},\"error\":{error},\"degraded\":{},\"last_us\":{}}}",
            json_str(&e.name),
            json_str(&e.version),
            e.bytes,
            e.degraded,
            e.last_us
        ));
    }
    out.push_str("],\"metrics\":[");
    for (i, m) in t.metrics.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"section\":{},\"name\":{},\"value\":{},\"unit\":{}}}",
            json_str(&m.section),
            json_str(&m.name),
            m.value,
            json_str(&m.unit)
        ));
    }
    out.push_str("],\"notes\":[");
    for (i, n) in t.notes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"section\":{},\"text\":{}}}",
            json_str(&n.section),
            json_str(&n.text)
        ));
    }
    out.push_str("],\"logs\":[");
    for (i, l) in t.logs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let level = match l.level {
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        };
        out.push_str(&format!(
            "{{\"t\":{:.2},\"level\":{},\"text\":{}}}",
            l.t,
            json_str(level),
            json_str(&l.text)
        ));
    }
    out.push_str("]}");
    out
}

/// Quote a string as a JSON string literal.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

mod panel;
#[cfg(test)]
mod tests;

pub use panel::draw;
