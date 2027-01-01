//! Overlay HUD module: replays Core's draw frame through `vise_draw_api_v1`.
//!
//! The host calls the registered callback on its overlay render thread every
//! frame; the frame is snapshotted from the [`SharedUi`] Core rebuilds on every
//! tick. Draw calls only - no natives on this thread.
//!
//! The table is append-only: commands that need a later ABI (sized text in
//! 1.8, gradients / clip rects / canvases in 1.10) are skipped when the host's
//! `size` does not cover them.

use super::host::{
    ViseDrawApiV1, ViseHost, ViseStrView, draw_api_size, draw_api_size_110,
};
use shrike_core::ui::{DrawCmd, ImageUpload, SharedUi};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

/// The frame to replay; set when the HUD is registered.
static FRAME: Mutex<Option<SharedUi>> = Mutex::new(None);

/// Image id -> (canvas id, width, height) on the host; only touched inside the
/// overlay callback.
static CANVASES: LazyLock<Mutex<HashMap<u64, (u32, u32, u32)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// `UiFrame::images_generation` last uploaded.
static SEEN_GENERATION: AtomicU64 = AtomicU64::new(u64::MAX);

/// Register the overlay callback with the host and remember `frame` as the
/// source of draw commands. Returns the host status (non-zero means Core UI
/// drawing is off).
pub fn register(host: &ViseHost, frame: SharedUi) -> i32 {
    if let Ok(mut slot) = FRAME.lock() {
        *slot = Some(frame);
    }
    host.register_hud(on_hud, std::ptr::null_mut())
}

/// Per-frame overlay callback: replays Core's draw frame through
/// `vise_draw_api_v1`. Runs on the overlay render thread; no natives here.
unsafe extern "C" fn on_hud(_user: *mut c_void, draw: *const ViseDrawApiV1) {
    if draw.is_null() {
        return;
    }
    let api = unsafe { &*draw };
    let ui = match FRAME.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => None,
    };
    let Some(ui) = ui else { return };

    // Refresh the viewport size, then snapshot the commands for this frame.
    let (cmds, uploads) = {
        let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
        frame.width = api.viewport_width;
        frame.height = api.viewport_height;
        let generation = frame.images_generation;
        let uploads = if SEEN_GENERATION.load(Ordering::Relaxed) != generation {
            SEEN_GENERATION.store(generation, Ordering::Relaxed);
            Some(frame.images.clone())
        } else {
            None
        };
        (frame.cmds.clone(), uploads)
    };

    let has_110 = api.size >= draw_api_size_110();
    if let Some(uploads) = uploads {
        unsafe { sync_canvases(api, &uploads, has_110) };
    }

    for cmd in cmds {
        match cmd {
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                rounding,
            } => {
                if let Some(draw_rect) = api.draw_rect {
                    unsafe {
                        draw_rect(
                            api.ctx,
                            x,
                            y,
                            w,
                            h,
                            color.r,
                            color.g,
                            color.b,
                            color.a,
                            rounding,
                        )
                    }
                }
            }
            DrawCmd::RectOutline {
                x,
                y,
                w,
                h,
                color,
                rounding,
                thickness,
            } => {
                if let Some(draw_outline) = api.draw_rect_outline {
                    unsafe {
                        draw_outline(
                            api.ctx,
                            x,
                            y,
                            w,
                            h,
                            color.r,
                            color.g,
                            color.b,
                            color.a,
                            rounding,
                            thickness,
                        )
                    }
                }
            }
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => {
                if let Some(draw_line) = api.draw_line {
                    unsafe {
                        draw_line(
                            api.ctx,
                            x1,
                            y1,
                            x2,
                            y2,
                            color.r,
                            color.g,
                            color.b,
                            color.a,
                            thickness,
                        )
                    }
                }
            }
            DrawCmd::GradientRect {
                x,
                y,
                w,
                h,
                from,
                to,
                direction,
                rounding: _,
            } => {
                // The host's gradient has no rounding: a rounded gradient is
                // drawn square here (the phone display rasterizes it round).
                if !has_110 {
                    continue;
                }
                if let Some(draw_gradient) = api.draw_rect_gradient {
                    unsafe {
                        draw_gradient(
                            api.ctx,
                            x,
                            y,
                            w,
                            h,
                            from.r,
                            from.g,
                            from.b,
                            from.a,
                            to.r,
                            to.g,
                            to.b,
                            to.a,
                            direction,
                        )
                    }
                }
            }
            DrawCmd::Text {
                x,
                y,
                text,
                size_px,
                color,
                align,
                weight,
                max_width,
                // The host's text call has no letter spacing: ignored here.
                letter_spacing: _,
            } => {
                if api.size < draw_api_size() {
                    continue;
                }
                let Some(draw_text_px) = api.draw_text_px else {
                    continue;
                };
                let text = if max_width > 0.0 {
                    unsafe { fit_text(api, &text, size_px, weight, max_width) }
                } else {
                    text
                };
                unsafe {
                    draw_text_px(
                        api.ctx,
                        x,
                        y,
                        ViseStrView::new(&text),
                        size_px,
                        weight,
                        color.r,
                        color.g,
                        color.b,
                        color.a,
                        align,
                    )
                }
            }
            DrawCmd::PushClip { x, y, w, h } => {
                if !has_110 {
                    continue;
                }
                if let Some(push) = api.push_clip_rect {
                    unsafe { push(api.ctx, x, y, w, h) };
                }
            }
            DrawCmd::PopClip => {
                if !has_110 {
                    continue;
                }
                if let Some(pop) = api.pop_clip_rect {
                    unsafe { pop(api.ctx) };
                }
            }
            DrawCmd::Image {
                id,
                x,
                y,
                w,
                h,
                color,
            } => {
                if !has_110 {
                    continue;
                }
                let canvas = CANVASES.lock().ok().and_then(|m| m.get(&id).copied());
                let (Some((canvas, _, _)), Some(draw_canvas)) = (canvas, api.draw_canvas) else {
                    continue;
                };
                unsafe {
                    draw_canvas(
                        api.ctx,
                        canvas,
                        x,
                        y,
                        w,
                        h,
                        color.r,
                        color.g,
                        color.b,
                        color.a,
                    )
                };
            }
        }
    }
}

/// Upload changed images as host canvases and release the ones that are gone.
unsafe fn sync_canvases(api: &ViseDrawApiV1, uploads: &[ImageUpload], has_110: bool) {
    let mut map = match CANVASES.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    if !has_110 {
        return;
    }
    let (Some(create), Some(update), Some(destroy)) =
        (api.create_canvas, api.update_canvas, api.destroy_canvas)
    else {
        return;
    };
    map.retain(|id, (canvas, _, _)| {
        if uploads.iter().any(|u| u.id == *id) {
            true
        } else {
            unsafe { destroy(api.ctx, *canvas) };
            false
        }
    });
    for upload in uploads {
        let stride = upload.width * 4;
        let bytes = (stride as usize) * (upload.height as usize);
        if upload.rgba.len() != bytes {
            continue;
        }
        match map.get_mut(&upload.id) {
            Some(slot) if slot.1 == upload.width && slot.2 == upload.height => {
                unsafe {
                    update(
                        api.ctx,
                        slot.0,
                        upload.rgba.as_ptr(),
                        upload.rgba.len(),
                        stride,
                    )
                };
            }
            Some(slot) => {
                unsafe { destroy(api.ctx, slot.0) };
                let canvas = unsafe { create(api.ctx, upload.width, upload.height) };
                if canvas != 0 {
                    unsafe {
                        update(
                            api.ctx,
                            canvas,
                            upload.rgba.as_ptr(),
                            upload.rgba.len(),
                            stride,
                        )
                    };
                    *slot = (canvas, upload.width, upload.height);
                } else {
                    map.remove(&upload.id);
                }
            }
            None => {
                let canvas = unsafe { create(api.ctx, upload.width, upload.height) };
                if canvas != 0 {
                    unsafe {
                        update(
                            api.ctx,
                            canvas,
                            upload.rgba.as_ptr(),
                            upload.rgba.len(),
                            stride,
                        )
                    };
                    map.insert(upload.id, (canvas, upload.width, upload.height));
                }
            }
        }
    }
}

/// Cut `text` to `max_width` pixels with a trailing `…` (needs ABI 1.8).
unsafe fn fit_text(
    api: &ViseDrawApiV1,
    text: &str,
    size_px: f32,
    weight: i32,
    max_width: f32,
) -> String {
    let Some(measure) = api.measure_text_px else {
        return text.to_string();
    };
    let width_of = |s: &str| -> f32 {
        let mut w = 0.0f32;
        let mut h = 0.0f32;
        unsafe { measure(api.ctx, ViseStrView::new(s), size_px, weight, &mut w, &mut h) };
        w
    };
    if width_of(text) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect();
        if width_of(&candidate) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut cut: String = chars[..lo].iter().collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use shrike_core::ui::{ALIGN_LEFT, Color, GRADIENT_VERTICAL, WEIGHT_REGULAR, shared};
    use std::sync::atomic::AtomicUsize;

    static CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static NEXT_CANVAS: AtomicUsize = AtomicUsize::new(1);

    fn record(s: String) {
        CALLS.lock().unwrap().push(s);
    }

    unsafe extern "C" fn rec_rect(_c: *mut c_void, x: f32, y: f32, w: f32, h: f32, _r: f32, _g: f32, _b: f32, _a: f32, rounding: f32) {
        record(format!("rect {x} {y} {w} {h} r{rounding}"));
    }
    unsafe extern "C" fn rec_outline(_c: *mut c_void, x: f32, y: f32, w: f32, h: f32, _r: f32, _g: f32, _b: f32, _a: f32, _rounding: f32, t: f32) {
        record(format!("outline {x} {y} {w} {h} t{t}"));
    }
    unsafe extern "C" fn rec_line(_c: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32, _r: f32, _g: f32, _b: f32, _a: f32, t: f32) {
        record(format!("line {x1} {y1} {x2} {y2} t{t}"));
    }
    unsafe extern "C" fn rec_gradient(_c: *mut c_void, x: f32, y: f32, w: f32, h: f32, _r0: f32, _g0: f32, _b0: f32, _a0: f32, _r1: f32, _g1: f32, _b1: f32, _a1: f32, dir: i32) {
        record(format!("gradient {x} {y} {w} {h} d{dir}"));
    }
    unsafe extern "C" fn rec_text(_c: *mut c_void, x: f32, y: f32, text: ViseStrView, size: f32, weight: i32, _r: f32, _g: f32, _b: f32, _a: f32, align: i32) {
        let s = unsafe { std::str::from_utf8(std::slice::from_raw_parts(text.data as *const u8, text.len)).unwrap() };
        record(format!("text {x} {y} {s} {size} w{weight} a{align}"));
    }
    unsafe extern "C" fn rec_measure(_c: *mut c_void, text: ViseStrView, _size: f32, _weight: i32, out_w: *mut f32, out_h: *mut f32) {
        let s = unsafe { std::str::from_utf8(std::slice::from_raw_parts(text.data as *const u8, text.len)).unwrap() };
        // 10 px per character
        unsafe {
            *out_w = s.chars().count() as f32 * 10.0;
            *out_h = 16.0;
        }
    }
    unsafe extern "C" fn rec_push_clip(_c: *mut c_void, x: f32, y: f32, w: f32, h: f32) {
        record(format!("push_clip {x} {y} {w} {h}"));
    }
    unsafe extern "C" fn rec_pop_clip(_c: *mut c_void) {
        record("pop_clip".to_string());
    }
    unsafe extern "C" fn rec_create_canvas(_c: *mut c_void, w: u32, h: u32) -> u32 {
        record(format!("create_canvas {w} {h}"));
        NEXT_CANVAS.fetch_add(1, Ordering::SeqCst) as u32
    }
    unsafe extern "C" fn rec_update_canvas(_c: *mut c_void, id: u32, _rgba: *const u8, len: usize, stride: u32) -> i32 {
        record(format!("update_canvas {id} {len} s{stride}"));
        0
    }
    unsafe extern "C" fn rec_draw_canvas(_c: *mut c_void, id: u32, x: f32, y: f32, w: f32, h: f32, _r: f32, _g: f32, _b: f32, _a: f32) -> i32 {
        record(format!("draw_canvas {id} {x} {y} {w} {h}"));
        0
    }
    unsafe extern "C" fn rec_destroy_canvas(_c: *mut c_void, id: u32) {
        record(format!("destroy_canvas {id}"));
    }

    fn fake_api() -> ViseDrawApiV1 {
        ViseDrawApiV1 {
            size: std::mem::size_of::<ViseDrawApiV1>() as u32,
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            draw_rect: Some(rec_rect),
            draw_rect_outline: Some(rec_outline),
            draw_line: Some(rec_line),
            draw_rect_gradient: Some(rec_gradient),
            draw_text_px: Some(rec_text),
            measure_text_px: Some(rec_measure),
            push_clip_rect: Some(rec_push_clip),
            pop_clip_rect: Some(rec_pop_clip),
            create_canvas: Some(rec_create_canvas),
            update_canvas: Some(rec_update_canvas),
            draw_canvas: Some(rec_draw_canvas),
            destroy_canvas: Some(rec_destroy_canvas),
            ..Default::default()
        }
    }

    #[test]
    fn replays_every_command_and_uploads_images_once() {
        let frame = shared();
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        {
            let mut f = frame.lock().unwrap();
            f.upload_image(7, 2, 2, vec![0u8; 16]);
            f.rect(1.0, 2.0, 3.0, 4.0, white, 5.0);
            f.rect_outline(1.0, 2.0, 3.0, 4.0, white, 2.0, 1.5);
            f.line(0.0, 0.0, 10.0, 20.0, white, 2.0);
            f.gradient_rect(0.0, 0.0, 10.0, 10.0, white, white, GRADIENT_VERTICAL, 0.0);
            f.text(5.0, 6.0, "hi", 14.0, white, ALIGN_LEFT, WEIGHT_REGULAR);
            f.text_max(5.0, 6.0, "abcdef", 14.0, white, ALIGN_LEFT, WEIGHT_REGULAR, 45.0);
            f.push_clip(0.0, 0.0, 100.0, 50.0);
            f.pop_clip();
            f.image(7, 10.0, 20.0, 30.0, 40.0, white);
        }
        *FRAME.lock().unwrap() = Some(frame.clone());
        CALLS.lock().unwrap().clear();
        SEEN_GENERATION.store(u64::MAX, Ordering::Relaxed);

        let api = fake_api();
        unsafe { on_hud(std::ptr::null_mut(), &api) };
        let calls = CALLS.lock().unwrap().clone();
        let expected = [
            "create_canvas 2 2".to_string(),
            "update_canvas 1 16 s8".to_string(),
            "rect 1 2 3 4 r5".to_string(),
            "outline 1 2 3 4 t1.5".to_string(),
            "line 0 0 10 20 t2".to_string(),
            "gradient 0 0 10 10 d1".to_string(),
            "text 5 6 hi 14 w0 a0".to_string(),
            // 6 chars * 10 px > 45 -> 4 chars + ellipsis
            "text 5 6 abcd… 14 w0 a0".to_string(),
            "push_clip 0 0 100 50".to_string(),
            "pop_clip".to_string(),
            "draw_canvas 1 10 20 30 40".to_string(),
        ];
        assert_eq!(calls, expected);

        // Second frame: the image is already uploaded, only the draw repeats.
        CALLS.lock().unwrap().clear();
        let mut f = frame.lock().unwrap();
        f.clear();
        f.image(7, 10.0, 20.0, 30.0, 40.0, white);
        drop(f);
        unsafe { on_hud(std::ptr::null_mut(), &api) };
        let calls = CALLS.lock().unwrap().clone();
        assert_eq!(calls, vec!["draw_canvas 1 10 20 30 40".to_string()]);
    }
}
