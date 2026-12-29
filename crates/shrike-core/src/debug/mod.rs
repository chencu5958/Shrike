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

mod panel;
#[cfg(test)]
mod tests;

pub use panel::draw;
