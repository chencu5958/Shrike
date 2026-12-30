//! The DebugUI panel: VM, Perf, Flame and Custom pages, drawn into the
//! overlay frame on top of the toast and the extensions.

use super::*;

// ---------------------------------------------------------------------------
// Panel drawing
// ---------------------------------------------------------------------------

pub(super) const X: f32 = 24.0;
pub(super) const Y: f32 = 24.0;
pub(super) const W: f32 = 560.0;
pub(super) const H: f32 = 470.0;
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
    let first = frame.cmds_mut().len();
    draw_panel(frame, t, view);
    let k = ((vw - 2.0 * X) / W).min((vh - 2.0 * Y) / H).min(1.0);
    if k < 0.999 {
        let cmds = frame.cmds_mut();
        scale_cmds(&mut cmds[first..], k);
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
            let (state, color) = match (&ext.error, ext.degraded) {
                (Some(_), _) => ("failed", RED),
                (None, true) => ("degraded", AMBER),
                (None, false) => ("loaded", GREEN),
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
        format!("ext events {} · log lines {}", t.ext_events, t.logs.len()),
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
        frame.text(
            x,
            y,
            format!("worst #{:.0}  {:.2} ms", worst.seq, worst.total_us as f32 / 1000.0),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_SEMIBOLD,
        );
        y += 17.0;
        frame.text_max(
            x,
            y,
            phase_text(worst),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
        y += 19.0;
    }
    if let Some(last) = last {
        frame.text(
            x,
            y,
            format!("last  #{:.0}  {:.2} ms", last.seq, last.total_us as f32 / 1000.0),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_SEMIBOLD,
        );
        y += 17.0;
        frame.text_max(
            x,
            y,
            phase_text(last),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
        y += 19.0;
        // After the tick, on the same clock: the host adapter's own work
        // (phone display, overlay, ...), when it reports any.
        frame.text_max(
            x,
            y,
            frame_text(last),
            12.0,
            WHITE,
            ALIGN_LEFT,
            WEIGHT_REGULAR,
            w,
        );
    }
}

/// The phase times of one sample, in ms (see [`TickSample`]).
fn phase_text(s: &TickSample) -> String {
    format!(
        "ui {:.2} · logic {:.2} · apps {:.2} · srk {:.2} · ext {:.2} · open {:.2} · fold {:.2} · sync {:.2} · host {:.2}",
        s.ui_us as f32 / 1000.0,
        s.logic_us as f32 / 1000.0,
        s.apps_us as f32 / 1000.0,
        s.srk_us as f32 / 1000.0,
        s.ext_us as f32 / 1000.0,
        s.open_us as f32 / 1000.0,
        s.fold_us as f32 / 1000.0,
        s.sync_us as f32 / 1000.0,
        s.host_us as f32 / 1000.0
    )
}

/// The `frame.*` spans of one sample (work after the tick), in ms.
fn frame_text(s: &TickSample) -> String {
    let mut out = format!("after tick {:.2} ms", s.frame_us as f32 / 1000.0);
    for sp in s.spans.iter().filter(|sp| sp.name.starts_with("frame.")) {
        out.push_str(&format!(
            " · {} {:.2}",
            sp.name.trim_start_matches("frame."),
            sp.dur_us as f32 / 1000.0
        ));
    }
    out
}

fn span_color(name: &str, depth: u8) -> Color {
    if depth == 0 {
        DIM
    } else if name == "ext.tick" {
        EXT_BAR
    } else if name.starts_with("ext:") {
        BLUE
    } else if name.starts_with("frame.") {
        VIOLET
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
            "tick #{} · {:.2} ms{} · {} span(s) · row = depth · wider = longer",
            sample.seq,
            sample.total_us as f32 / 1000.0,
            if sample.frame_us > 0 {
                format!(" (+{:.2} after)", sample.frame_us as f32 / 1000.0)
            } else {
                String::new()
            },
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
    // The tick, plus what the host adapter did after it on the same clock.
    let scale = sample.total_us.saturating_add(sample.frame_us).max(100) as f32;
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
