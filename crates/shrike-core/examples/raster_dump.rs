//! Render a dev-shim op list (`__shrike.glass` from the dev page) through the
//! software rasterizer and write raw RGBA8, to look at the phone screen
//! without the game:
//!
//!   node -e "…dump ops as JSON…" > ops.json
//!   cargo run --example raster_dump -- ops.json 690 1206 out.rgba
//!
//! The PNG conversion is one `python -c` away (PIL `Image.frombytes`).

use shrike_core::json::{self, Json};
use shrike_core::raster;
use shrike_core::ui::{Color, DrawCmd};

fn f(v: &Json, key: &str, default: f64) -> f32 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(default) as f32
}

fn color(v: &Json) -> Color {
    Color::rgba(f(v, "r", 0.0), f(v, "g", 0.0), f(v, "b", 0.0), f(v, "a", 1.0))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: raster_dump ops.json width height out.rgba");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).expect("ops.json");
    let w: u32 = args[2].parse().expect("width");
    let h: u32 = args[3].parse().expect("height");
    let ops = json::parse(&text).expect("json");
    let list = match &ops {
        Json::Array(items) => items,
        _ => panic!("expected an array of ops"),
    };
    let mut cmds = Vec::new();
    for op in list {
        let kind = op.get("op").and_then(|k| k.as_str()).unwrap_or("");
        match kind {
            "rect" => cmds.push(DrawCmd::Rect {
                x: f(op, "x", 0.0),
                y: f(op, "y", 0.0),
                w: f(op, "w", 0.0),
                h: f(op, "h", 0.0),
                color: color(op),
                rounding: f(op, "rad", 0.0),
            }),
            "outline" => cmds.push(DrawCmd::RectOutline {
                x: f(op, "x", 0.0),
                y: f(op, "y", 0.0),
                w: f(op, "w", 0.0),
                h: f(op, "h", 0.0),
                color: color(op),
                rounding: f(op, "rad", 0.0),
                thickness: f(op, "t", 1.0),
            }),
            "line" => cmds.push(DrawCmd::Line {
                x1: f(op, "x1", 0.0),
                y1: f(op, "y1", 0.0),
                x2: f(op, "x2", 0.0),
                y2: f(op, "y2", 0.0),
                color: color(op),
                thickness: f(op, "t", 1.0),
            }),
            "gradient" => cmds.push(DrawCmd::GradientRect {
                x: f(op, "x", 0.0),
                y: f(op, "y", 0.0),
                w: f(op, "w", 0.0),
                h: f(op, "h", 0.0),
                from: Color::rgba(f(op, "r0", 0.0), f(op, "g0", 0.0), f(op, "b0", 0.0), f(op, "a0", 1.0)),
                to: Color::rgba(f(op, "r1", 0.0), f(op, "g1", 0.0), f(op, "b1", 0.0), f(op, "a1", 1.0)),
                direction: f(op, "dir", 0.0) as i32,
                rounding: f(op, "rad", 0.0),
            }),
            "text" => cmds.push(DrawCmd::Text {
                x: f(op, "x", 0.0),
                y: f(op, "y", 0.0),
                text: op.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                size_px: f(op, "size", 16.0),
                color: color(op),
                align: f(op, "align", 0.0) as i32,
                weight: f(op, "weight", 0.0) as i32,
                max_width: f(op, "max", 0.0),
                letter_spacing: f(op, "ls", 0.0),
            }),
            "clip" => cmds.push(DrawCmd::PushClip {
                x: f(op, "x", 0.0),
                y: f(op, "y", 0.0),
                w: f(op, "w", 0.0),
                h: f(op, "h", 0.0),
            }),
            "unclip" => cmds.push(DrawCmd::PopClip),
            _ => {}
        }
    }
    // Repeat with warmup: the first run pays allocation/caching costs, so
    // report the best and the mean of the remaining runs (a stable number
    // to optimize against).
    let repeat: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut samples: Vec<f64> = Vec::new();
    let mut rgba = Vec::new();
    for i in 0..repeat + 3 {
        let started = std::time::Instant::now();
        rgba = raster::render(&cmds, &[], w, h);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        if i >= 3 {
            samples.push(ms);
        }
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let best = samples.first().copied().unwrap_or(0.0);
    let mean = if samples.is_empty() {
        0.0
    } else {
        samples.iter().sum::<f64>() / samples.len() as f64
    };
    eprintln!(
        "{} commands -> {} bytes: best {:.2} ms, mean {:.2} ms over {} runs",
        cmds.len(),
        rgba.len(),
        best,
        mean,
        samples.len(),
    );
    std::fs::write(&args[4], rgba).expect("write rgba");
}
