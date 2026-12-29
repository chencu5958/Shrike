//! Temporary probe: how the MP4 backend behaves at the game's ~15 Hz tick rate.
use shrike_core::video::Video;
use std::time::{Duration, Instant};

fn main() {
    let p = std::env::args().nth(1).expect("mp4 path");
    let mut v = Video::open_mp4("u2", &p).unwrap();
    println!(
        "{}x{} fps={:.3} duration={:.3} count={}",
        v.width,
        v.height,
        v.fps,
        v.duration(),
        (v.duration() * v.fps).round()
    );
    if let Some(sec) = std::env::args().nth(2).and_then(|s| s.parse::<f64>().ok()) {
        v.seek(sec * v.fps);
        println!("seek to {sec}");
    }
    let start = Instant::now();
    let mut ticks = 0u32;
    let mut news = 0u32;
    let mut changes = 0u32;
    let mut prev: Vec<u8> = Vec::new();
    let mut max_ms = 0.0f64;
    let mut sum_ms = 0.0f64;
    while start.elapsed() < Duration::from_secs(10) {
        let t0 = Instant::now();
        let frame = v.frame();
        let new = v.expand(frame);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        sum_ms += ms;
        if ms > max_ms {
            max_ms = ms;
        }
        if new {
            news += 1;
            if prev.is_empty() || v.pixels() != &prev[..] {
                changes += 1;
                prev = v.pixels().to_vec();
            }
        }
        ticks += 1;
        if ticks <= 40 || ticks % 15 == 0 {
            println!(
                "tick {ticks:3} t={:.3} frame={} new={} expand_ms={:.2} time={:.3}",
                start.elapsed().as_secs_f64(),
                frame,
                new,
                ms,
                v.time()
            );
        }
        std::thread::sleep(Duration::from_millis(66));
    }
    println!(
        "ticks={ticks} new={news} pixelchanges={changes} expand_ms avg={:.2} max={:.2}",
        sum_ms / ticks as f64,
        max_ms
    );
}
