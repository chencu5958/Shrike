//! Easing curves and tween evaluation for the UI kit's animations.
//!
//! `@shrike/ui`'s `animate` / `animateTo` are a thin wrapper around this: the
//! extension runtime hands over `(from, to, duration, delay, ease, loop,
//! alternate)` once and then asks for the value on each frame, so the easing
//! math (and the pass / loop bookkeeping) runs in Rust, not in QuickJS.

/// Easing curves, anime.js names (`outCubic`, `inOutSine`, `outBack` ...).
fn in_quad(t: f64) -> f64 {
    t * t
}
fn out_quad(t: f64) -> f64 {
    1.0 - (1.0 - t) * (1.0 - t)
}
fn in_out_quad(t: f64) -> f64 {
    if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
    }
}
fn in_cubic(t: f64) -> f64 {
    t * t * t
}
fn out_cubic(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}
fn in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}
fn in_quart(t: f64) -> f64 {
    t.powi(4)
}
fn out_quart(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(4)
}
fn in_out_quart(t: f64) -> f64 {
    if t < 0.5 {
        8.0 * t.powi(4)
    } else {
        1.0 - (-2.0 * t + 2.0).powi(4) / 2.0
    }
}
fn in_quint(t: f64) -> f64 {
    t.powi(5)
}
fn out_quint(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(5)
}
fn in_out_quint(t: f64) -> f64 {
    if t < 0.5 {
        16.0 * t.powi(5)
    } else {
        1.0 - (-2.0 * t + 2.0).powi(5) / 2.0
    }
}
fn in_sine(t: f64) -> f64 {
    1.0 - (t * std::f64::consts::FRAC_PI_2).cos()
}
fn out_sine(t: f64) -> f64 {
    (t * std::f64::consts::FRAC_PI_2).sin()
}
fn in_out_sine(t: f64) -> f64 {
    -((std::f64::consts::PI * t).cos() - 1.0) / 2.0
}
fn in_expo(t: f64) -> f64 {
    if t == 0.0 {
        0.0
    } else {
        (10.0 * t - 10.0).exp2()
    }
}
fn out_expo(t: f64) -> f64 {
    if t == 1.0 {
        1.0
    } else {
        1.0 - (-10.0 * t).exp2()
    }
}
fn in_out_expo(t: f64) -> f64 {
    if t == 0.0 {
        0.0
    } else if t == 1.0 {
        1.0
    } else if t < 0.5 {
        (20.0 * t - 10.0).exp2() / 2.0
    } else {
        (2.0 - (-20.0 * t + 10.0).exp2()) / 2.0
    }
}
fn in_circ(t: f64) -> f64 {
    1.0 - (1.0 - t * t).max(0.0).sqrt()
}
fn out_circ(t: f64) -> f64 {
    (1.0 - (t - 1.0) * (t - 1.0)).max(0.0).sqrt()
}
fn in_out_circ(t: f64) -> f64 {
    if t < 0.5 {
        (1.0 - (1.0 - (2.0 * t).powi(2)).max(0.0).sqrt()) / 2.0
    } else {
        ((1.0 - (-2.0 * t + 2.0).powi(2)).max(0.0).sqrt() + 1.0) / 2.0
    }
}
fn in_back(t: f64) -> f64 {
    const C3: f64 = 1.70158;
    (C3 + 1.0) * t.powi(3) - C3 * t * t
}
fn out_back(t: f64) -> f64 {
    const C3: f64 = 1.70158;
    1.0 + (C3 + 1.0) * (t - 1.0).powi(3) + C3 * (t - 1.0) * (t - 1.0)
}
fn in_out_back(t: f64) -> f64 {
    const C2: f64 = 1.70158 * 1.525;
    if t < 0.5 {
        (2.0 * t).powi(2) * ((C2 + 1.0) * 2.0 * t - C2) / 2.0
    } else {
        ((2.0 * t - 2.0).powi(2) * ((C2 + 1.0) * (t * 2.0 - 2.0) + C2) + 2.0) / 2.0
    }
}
fn in_elastic(t: f64) -> f64 {
    let c4 = 2.0 * std::f64::consts::PI / 3.0;
    if t == 0.0 || t == 1.0 {
        return t;
    }
    -(10.0 * t - 10.0).exp2() * ((t * 10.0 - 10.75) * c4).sin()
}
fn out_elastic(t: f64) -> f64 {
    let c4 = 2.0 * std::f64::consts::PI / 3.0;
    if t == 0.0 || t == 1.0 {
        return t;
    }
    (-10.0 * t).exp2() * ((t * 10.0 - 0.75) * c4).sin() + 1.0
}
fn in_out_elastic(t: f64) -> f64 {
    let c5 = 2.0 * std::f64::consts::PI / 4.5;
    if t == 0.0 || t == 1.0 {
        return t;
    }
    if t < 0.5 {
        -((20.0 * t - 10.0).exp2() * ((20.0 * t - 11.125) * c5).sin()) / 2.0
    } else {
        ((-20.0 * t + 10.0).exp2() * ((20.0 * t - 11.125) * c5).sin()) / 2.0 + 1.0
    }
}
fn out_bounce(t: f64) -> f64 {
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let t = t - 1.5 / D1;
        N1 * t * t + 0.75
    } else if t < 2.5 / D1 {
        let t = t - 2.25 / D1;
        N1 * t * t + 0.9375
    } else {
        let t = t - 2.625 / D1;
        N1 * t * t + 0.984375
    }
}
fn in_bounce(t: f64) -> f64 {
    1.0 - out_bounce(1.0 - t)
}
fn in_out_bounce(t: f64) -> f64 {
    if t < 0.5 {
        (1.0 - out_bounce(1.0 - 2.0 * t)) / 2.0
    } else {
        (1.0 + out_bounce(2.0 * t - 1.0)) / 2.0
    }
}

/// The easing function called `name`; `None` when there is no such curve.
pub fn ease_fn(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "linear" => |t: f64| t,
        "inQuad" => in_quad,
        "outQuad" => out_quad,
        "inOutQuad" => in_out_quad,
        "inCubic" => in_cubic,
        "outCubic" => out_cubic,
        "inOutCubic" => in_out_cubic,
        "inQuart" => in_quart,
        "outQuart" => out_quart,
        "inOutQuart" => in_out_quart,
        "inQuint" => in_quint,
        "outQuint" => out_quint,
        "inOutQuint" => in_out_quint,
        "inSine" => in_sine,
        "outSine" => out_sine,
        "inOutSine" => in_out_sine,
        "inExpo" => in_expo,
        "outExpo" => out_expo,
        "inOutExpo" => in_out_expo,
        "inCirc" => in_circ,
        "outCirc" => out_circ,
        "inOutCirc" => in_out_circ,
        "inBack" => in_back,
        "outBack" => out_back,
        "inOutBack" => in_out_back,
        "inElastic" => in_elastic,
        "outElastic" => out_elastic,
        "inOutElastic" => in_out_elastic,
        "inBounce" => in_bounce,
        "outBounce" => out_bounce,
        "inOutBounce" => in_out_bounce,
        _ => return None,
    })
}

/// Evaluate a named curve at linear progress `t`; an unknown name falls back
/// to `outCubic`, like the kit's `easeOf`.
pub fn ease(name: &str, t: f64) -> f64 {
    ease_fn(name).unwrap_or(out_cubic)(t)
}

/// One running animation of a number (the `Tween` of `@shrike/ui`).
#[derive(Clone, Copy)]
pub struct Tween {
    from: f64,
    to: f64,
    duration: f64,
    delay: f64,
    ease: fn(f64) -> f64,
    loops: f64, // extra passes; INFINITY = forever
    alternate: bool,
    elapsed: f64, // ms since the start, delay included
    pass: f64,
    cur: f64,
    cur_t: f64,
    finished: bool,
    paused: bool,
    last_now: Option<f64>,
}

impl Tween {
    /// `loops` counts the extra passes after the first; `INFINITY` loops forever.
    pub fn new(
        from: f64,
        to: f64,
        duration: f64,
        delay: f64,
        ease_name: &str,
        loops: f64,
        alternate: bool,
    ) -> Self {
        Self {
            from,
            to,
            duration: duration.max(1.0),
            delay: delay.max(0.0),
            ease: ease_fn(ease_name).unwrap_or(out_cubic),
            // A negative count means forever (JSON has no Infinity).
            loops: if loops < 0.0 || !loops.is_finite() { f64::INFINITY } else { loops.floor() },
            alternate,
            elapsed: 0.0,
            pass: 0.0,
            cur: from,
            cur_t: 0.0,
            finished: false,
            paused: false,
            last_now: None,
        }
    }

    pub fn value(&self) -> f64 {
        self.cur
    }
    pub fn t(&self) -> f64 {
        self.cur_t
    }
    pub fn done(&self) -> bool {
        self.finished
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// The value at linear progress `t` of pass `pass`.
    fn at(&self, pass: f64, t: f64) -> f64 {
        let reverse = self.alternate && (pass as i64) % 2 == 1;
        let eased = (self.ease)(t);
        self.from + (self.to - self.from) * if reverse { 1.0 - eased } else { eased }
    }

    /// Advance by `dt` milliseconds (never negative). Returns the value.
    pub fn tick(&mut self, dt: f64) -> f64 {
        if self.finished || self.paused {
            return self.cur;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed <= self.delay {
            return self.cur;
        }
        let local = self.elapsed - self.delay;
        let total = self.duration * (self.loops + 1.0);
        let clamped = local.min(total);
        let mut pass = (clamped / self.duration).floor();
        let mut within = clamped - pass * self.duration;
        // A tick that lands exactly on the end of a pass shows that pass's end
        // value, not the next pass's start value.
        if within == 0.0 && pass > 0.0 {
            pass -= 1.0;
            within = self.duration;
        }
        if pass > self.loops {
            pass = self.loops;
        }
        let t = within / self.duration;
        self.pass = pass;
        self.cur_t = t;
        self.cur = self.at(pass, t);
        if clamped >= total {
            self.finished = true;
        }
        self.cur
    }

    /// Advance to host-clock time `now_ms`; the first call after creation
    /// (or a restart) only starts the clock.
    pub fn tick_clock(&mut self, now_ms: f64) -> f64 {
        if self.finished {
            return self.cur;
        }
        let dt = match self.last_now {
            None => 0.0,
            Some(last) => (now_ms - last).max(0.0),
        };
        self.last_now = Some(now_ms);
        self.tick(dt)
    }

    /// Jump to linear progress `t` (0..1) of the current pass.
    pub fn seek(&mut self, t: f64) {
        if self.finished {
            return;
        }
        let clamped = t.clamp(0.0, 1.0);
        self.elapsed = self.delay + self.pass * self.duration + clamped * self.duration;
        self.cur_t = clamped;
        self.cur = self.at(self.pass, clamped);
    }

    /// Stop for good: no more ticks, the value stays where it is.
    pub fn cancel(&mut self) {
        self.finished = true;
    }

    /// Start again from the beginning (delay included).
    pub fn restart(&mut self) {
        self.elapsed = 0.0;
        self.pass = 0.0;
        self.finished = false;
        self.cur = self.from;
        self.cur_t = 0.0;
        self.last_now = None;
    }
}


/// Options of a native tween call, as the shim passes them (JSON text):
/// `{ "from": 0, "each": 60, "duration": 300, "delay": 0, "ease": "outCubic",
/// "loops": 0, "alternate": false }`. Missing fields take the kit's defaults.
#[derive(Clone, Debug)]
pub struct Opts {
    /// Starting value of a new keyed transition (`shrike.anim.to`).
    pub from: f64,
    /// Delay between neighbours of `shrike.anim.stagger`.
    pub each: f64,
    pub duration: f64,
    pub delay: f64,
    pub ease: String,
    pub loops: f64,
    pub alternate: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            from: 0.0,
            each: 60.0,
            duration: 300.0,
            delay: 0.0,
            ease: "outCubic".to_string(),
            loops: 0.0,
            alternate: false,
        }
    }
}

impl Opts {
    pub fn parse(text: &str) -> Self {
        let mut o = Self::default();
        let Ok(v) = crate::json::parse(text) else {
            return o;
        };
        if let Some(x) = v.get("from").and_then(|x| x.as_f64()) {
            o.from = x;
        }
        if let Some(x) = v.get("each").and_then(|x| x.as_f64()) {
            o.each = x;
        }
        if let Some(x) = v.get("duration").and_then(|x| x.as_f64()) {
            o.duration = x;
        }
        if let Some(x) = v.get("delay").and_then(|x| x.as_f64()) {
            o.delay = x;
        }
        if let Some(x) = v.get("ease").and_then(|x| x.as_str()) {
            o.ease = x.to_string();
        }
        if let Some(x) = v.get("loops").and_then(|x| x.as_f64()) {
            // -1 means forever (JSON has no Infinity).
            o.loops = if x < 0.0 { f64::INFINITY } else { x };
        }
        if let Some(crate::json::Json::Bool(b)) = v.get("alternate") {
            o.alternate = *b;
        }
        o
    }

    /// A tween with these options, starting `delay` ms late.
    pub fn tween(&self, from: f64, to: f64, delay: f64) -> Tween {
        Tween::new(from, to, self.duration, delay, &self.ease, self.loops, self.alternate)
    }
}

/// Tweens run one after another (`shrike.anim.sequence`): the next one starts
/// (from the beginning) once the current one has finished.
#[derive(Default)]
pub struct Sequence {
    ids: Vec<u32>,
    index: usize,
    last_now: Option<f64>,
}

impl Sequence {
    pub fn new(ids: Vec<u32>) -> Self {
        Self { ids, index: 0, last_now: None }
    }

    pub fn done(&self) -> bool {
        self.index >= self.ids.len()
    }

    /// Stop every tween of the sequence.
    pub fn cancel(&mut self, anims: &mut std::collections::HashMap<u32, Tween>) {
        for id in &self.ids {
            if let Some(tw) = anims.get_mut(id) {
                tw.cancel();
            }
        }
        self.index = self.ids.len();
    }

    /// Advance to host-clock time `now_ms`; the first call only starts the clock.
    pub fn tick_clock(&mut self, anims: &mut std::collections::HashMap<u32, Tween>, now_ms: f64) {
        let dt = match self.last_now {
            None => 0.0,
            Some(last) => (now_ms - last).max(0.0),
        };
        self.last_now = Some(now_ms);
        self.tick(anims, dt);
    }

    /// Advance by `dt` ms: tick the current tween; when it is done the next
    /// one starts on the following tick (so each step gets its own frame).
    pub fn tick(&mut self, anims: &mut std::collections::HashMap<u32, Tween>, dt: f64) {
        if self.done() {
            return;
        }
        let id = self.ids[self.index];
        match anims.get_mut(&id) {
            Some(tw) => {
                tw.tick(dt);
                if !tw.done() {
                    return;
                }
            }
            None => {}
        }
        self.index += 1;
        if self.index < self.ids.len() {
            if let Some(next) = anims.get_mut(&self.ids[self.index]) {
                next.restart();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_curve_runs_from_zero_to_one() {
        for name in [
            "linear", "inQuad", "outQuad", "inOutQuad", "inCubic", "outCubic", "inOutCubic",
            "inQuart", "outQuart", "inOutQuart", "inQuint", "outQuint", "inOutQuint", "inSine",
            "outSine", "inOutSine", "inExpo", "outExpo", "inOutExpo", "inCirc", "outCirc",
            "inOutCirc", "inBack", "outBack", "inOutBack", "inElastic", "outElastic",
            "inOutElastic", "inBounce", "outBounce", "inOutBounce",
        ] {
            let f = ease_fn(name).unwrap_or_else(|| panic!("missing curve {name}"));
            assert!((f(0.0)).abs() < 1e-9, "{name}(0)");
            assert!((f(1.0) - 1.0).abs() < 1e-9, "{name}(1)");
        }
        assert!(ease("outBack", 0.7) > 1.0);
        assert!(ease("outBounce", 0.9) < 1.0);
        assert!((ease("outCubic", 0.5) - 0.875).abs() < 1e-9);
        assert!((ease("noSuchCurve", 0.25) - out_cubic(0.25)).abs() < 1e-9);
    }

    #[test]
    fn a_tween_eases_from_to_over_its_duration() {
        let mut tw = Tween::new(0.0, 100.0, 200.0, 0.0, "linear", 0.0, false);
        assert_eq!(tw.value(), 0.0);
        assert!((tw.tick(100.0) - 50.0).abs() < 1e-9);
        assert!((tw.t() - 0.5).abs() < 1e-9);
        assert!((tw.tick(100.0) - 100.0).abs() < 1e-9);
        assert!(tw.done());
        assert_eq!(tw.tick(50.0), 100.0, "a finished tween stays at its end");
    }

    #[test]
    fn the_delay_holds_the_start_value() {
        let mut tw = Tween::new(10.0, 20.0, 100.0, 50.0, "linear", 0.0, false);
        assert_eq!(tw.tick(50.0), 10.0);
        assert!((tw.tick(50.0) - 15.0).abs() < 1e-9);
    }

    #[test]
    fn loops_and_alternate_walk_back() {
        let mut tw = Tween::new(0.0, 10.0, 100.0, 0.0, "linear", 1.0, true);
        assert!((tw.tick(100.0) - 10.0).abs() < 1e-9);
        assert!(!tw.done());
        assert!((tw.tick(50.0) - 5.0).abs() < 1e-9, "second pass runs backwards");
        assert!((tw.tick(50.0) - 0.0).abs() < 1e-9);
        assert!(tw.done());
        // A tick landing exactly on the end of a pass shows that pass's end.
        let mut tw = Tween::new(0.0, 10.0, 100.0, 0.0, "linear", 1.0, false);
        assert!((tw.tick(100.0) - 10.0).abs() < 1e-9);
        assert!((tw.tick(0.0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn the_clock_mode_starts_on_the_first_call() {
        let mut tw = Tween::new(0.0, 100.0, 100.0, 0.0, "linear", 0.0, false);
        assert_eq!(tw.tick_clock(1000.0), 0.0, "first call only starts the clock");
        assert!((tw.tick_clock(1050.0) - 50.0).abs() < 1e-9);
        assert!((tw.tick_clock(1200.0) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn paused_keeps_the_clock_running_but_not_the_value() {
        let mut tw = Tween::new(0.0, 100.0, 100.0, 0.0, "linear", 0.0, false);
        tw.tick_clock(1000.0);
        tw.set_paused(true);
        assert_eq!(tw.tick_clock(1050.0), 0.0);
        tw.set_paused(false);
        // 1050..1150 moved it, not the paused half.
        assert!((tw.tick_clock(1150.0) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn a_sequence_runs_its_tweens_one_after_another() {
        let mut anims = std::collections::HashMap::new();
        anims.insert(1, Tween::new(0.0, 10.0, 100.0, 0.0, "linear", 0.0, false));
        anims.insert(2, Tween::new(0.0, 10.0, 100.0, 0.0, "linear", 0.0, false));
        let mut seq = Sequence::new(vec![1, 2]);
        assert!(!seq.done());
        seq.tick(&mut anims, 100.0);
        assert!(!seq.done(), "the first tween just ended");
        assert_eq!(anims[&2].value(), 0.0, "the second one has not started");
        seq.tick(&mut anims, 100.0);
        assert!(seq.done());
        assert!((anims[&2].value() - 10.0).abs() < 1e-9);
        seq.cancel(&mut anims);
        assert!(seq.done());
        assert!(anims[&1].done() && anims[&2].done());
    }

    #[test]
    fn seek_and_restart_jump_to_a_progress() {
        let mut tw = Tween::new(0.0, 100.0, 100.0, 0.0, "linear", 0.0, false);
        tw.seek(0.25);
        assert!((tw.value() - 25.0).abs() < 1e-9);
        assert!((tw.t() - 0.25).abs() < 1e-9);
        assert!((tw.tick(50.0) - 75.0).abs() < 1e-9, "continues from the seeked time");
        tw.restart();
        assert_eq!(tw.value(), 0.0);
        assert!(!tw.done());
    }
}
