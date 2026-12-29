//! The `__shrike_*` globals the shim calls into: every way JavaScript reaches
//! Core (logs, events, ui ops, phone, bus, http, ...).

use super::*;
use super::assets::{draw_picture_image, draw_video_image, resolve_asset, target};

/// Install the `__shrike_*` globals and evaluate the shim into `ctx`.
pub(super) fn install(
    ctx: &rquickjs::Ctx<'_>,
    shared: &Rc<RefCell<Shared>>,
    ui: &SharedUi,
    phone: &Arc<PhoneShared>,
    apps: &Arc<crate::apps::Apps>,
) -> rquickjs::Result<()> {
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
                let mut s = s.borrow_mut();
                s.cur_ext = name.trim_start_matches("phone:").to_string();
                s.span_begin(format!("ext:{name}"));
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
                    v.get(13).copied().unwrap_or(0.0) as f32,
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
            Function::new(
                ctx.clone(),
                move |id: String, label: String, keys: Option<Vec<i32>>| {
                    let keys = match keys {
                        // null: the phone's own navigation stays live.
                        None => crate::phone::AppKeys::Game,
                        Some(vk) => {
                            let mut map = crate::phone::KeyMap::DEFAULT.vk;
                            for (i, code) in
                                vk.iter().take(crate::phone::ACTION_COUNT).enumerate()
                            {
                                map[i] = if *code > 0 && *code < 256 {
                                    *code as u32
                                } else {
                                    crate::phone::VK_UNBOUND
                                };
                            }
                            crate::phone::AppKeys::App(crate::phone::KeyMap::new(map))
                        }
                    };
                    apps.add_app(&id, &label, keys);
                },
            )?,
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
        let keys = phone.clone();
        globals.set(
            "__shrike_phone_keys",
            Function::new(ctx.clone(), move || -> Vec<String> {
                let mask = keys.take_keys();
                [
                    (crate::phone::KEY_UP, "up"),
                    (crate::phone::KEY_DOWN, "down"),
                    (crate::phone::KEY_LEFT, "left"),
                    (crate::phone::KEY_RIGHT, "right"),
                    (crate::phone::KEY_ACCEPT, "accept"),
                    (crate::phone::KEY_BACK, "back"),
                ]
                .into_iter()
                .filter(|(bit, _)| mask & bit != 0)
                .map(|(_, name)| name.to_string())
                .collect()
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_text",
            Function::new(ctx.clone(), move || -> String { phone.take_typed() })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_text_focus",
            Function::new(ctx.clone(), move |on: bool| { phone.set_text_focus(on) })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_paused",
            Function::new(ctx.clone(), move || -> bool { apps.paused() })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_ext_runs",
            Function::new(ctx.clone(), move |name: String| -> bool {
                !apps.paused() || apps.runs_while_paused(&name)
            })?,
        )?;
    }
    {
        let s = shared.clone();
        globals.set(
            "__shrike_game_language",
            Function::new(ctx.clone(), move || -> String {
                s.borrow().language.clone()
            })?,
        )?;
    }
    {
        let s = shared.clone();
        globals.set(
            "__shrike_game_language_id",
            Function::new(ctx.clone(), move || -> i32 { s.borrow().language_id })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_publish",
            Function::new(ctx.clone(), move |ext: String, key: String, json: String| -> String {
                apps.publish(&ext, &key, &json).err().unwrap_or_default()
            })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_emit",
            Function::new(ctx.clone(), move |ext: String, key: String, json: String| -> String {
                apps.emit(&ext, &key, &json).err().unwrap_or_default()
            })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_get",
            Function::new(ctx.clone(), move |ext: String, key: String| -> String {
                apps.get(&ext, &key).unwrap_or_default()
            })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_subscribe",
            Function::new(ctx.clone(), move |ext: String, pattern: String| -> String {
                apps.subscribe(&ext, &pattern).err().unwrap_or_default()
            })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_unsubscribe",
            Function::new(ctx.clone(), move |ext: String, pattern: String| {
                apps.unsubscribe(&ext, &pattern)
            })?,
        )?;
    }
    {
        let apps = apps.clone();
        globals.set(
            "__shrike_bus_take",
            Function::new(ctx.clone(), move |ext: String| -> String { apps.take(&ext) })?,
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
    {
        let ui = ui.clone();
        let phone = phone.clone();
        globals.set(
            "__shrike_ui_image",
            Function::new(
                ctx.clone(),
                move |id: String, x: f64, y: f64, w: f64, h: f64, a: f64| {
                    draw_video_image(
                        &ui,
                        &phone,
                        &id,
                        x as f32,
                        y as f32,
                        w as f32,
                        h as f32,
                        a as f32,
                    );
                },
            )?,
        )?;
    }
    {
        let phone = phone.clone();
        let shared = shared.clone();
        let apps = apps.clone();
        globals.set(
            "__shrike_phone_video",
            Function::new(ctx.clone(), move |ext: String, id: String, file: String| -> String {
                let Some(path) = resolve_asset(&shared.borrow(), &file) else {
                    return String::new();
                };
                let is_mp4 = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("mp4"))
                    .unwrap_or(false);
                let opened = if is_mp4 {
                    crate::video::Video::open_mp4(&id, &path.to_string_lossy())
                } else {
                    match std::fs::read(&path) {
                        Ok(bytes) => crate::video::Video::open(&id, &bytes),
                        Err(e) => Err(e.to_string()),
                    }
                };
                match opened {
                    Ok(v) => {
                        let info = format!(
                            "{{\"width\":{},\"height\":{},\"count\":{},\"fps\":{},\"duration\":{}}}",
                            v.width,
                            v.height,
                            v.count,
                            v.fps,
                            v.duration()
                        );
                        phone
                            .videos
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(id.clone(), v);
                        apps.video_opened(&ext, &id);
                        info
                    }
                    Err(_) => String::new(),
                }
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_video_state",
            Function::new(ctx.clone(), move |id: String| -> String {
                let videos = phone.videos.lock().unwrap_or_else(|e| e.into_inner());
                match videos.get(&id) {
                    Some(v) => format!(
                        "{{\"frame\":{},\"count\":{},\"fps\":{},\"playing\":{},\"time\":{},\"duration\":{}}}",
                        v.frame(),
                        v.count,
                        v.fps,
                        v.is_playing(),
                        v.time(),
                        v.duration()
                    ),
                    None => String::new(),
                }
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_video_control",
            Function::new(
                ctx.clone(),
                move |id: String, action: String, value: f64| {
                    let mut videos = phone.videos.lock().unwrap_or_else(|e| e.into_inner());
                    match action.as_str() {
                        "close" => {
                            videos.remove(&id);
                        }
                        _ => {
                            if let Some(v) = videos.get_mut(&id) {
                                match action.as_str() {
                                    "play" => v.set_playing(true),
                                    "pause" => v.set_playing(false),
                                    "toggle" => v.set_playing(!v.is_playing()),
                                    "seek" => v.seek(value),
                                    _ => {}
                                }
                            }
                        }
                    }
                },
            )?,
        )?;
    }
    {
        let phone = phone.clone();
        let shared = shared.clone();
        let apps = apps.clone();
        globals.set(
            "__shrike_phone_audio",
            Function::new(ctx.clone(), move |ext: String, id: String, file: String| -> String {
                let Some(path) = resolve_asset(&shared.borrow(), &file) else {
                    return String::new();
                };
                match phone.audio().open(&id, &path) {
                    Some(duration) => {
                        apps.audio_opened(&ext, &id);
                        format!("{{\"duration\":{duration}}}")
                    }
                    None => String::new(),
                }
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_audio_state",
            Function::new(ctx.clone(), move |id: String| -> String {
                let audio = phone.audio();
                if audio.id() != id {
                    return String::new();
                }
                let (playing, position, duration) = audio.state();
                format!(
                    "{{\"playing\":{playing},\"position\":{position},\"duration\":{duration}}}"
                )
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_audio_bands",
            Function::new(ctx.clone(), move |id: String, count: f64| -> String {
                let audio = phone.audio();
                if audio.id() != id {
                    return String::new();
                }
                let n = if count > 0.0 { count as usize } else { 16 };
                let bands = audio.bands(n.clamp(1, 64));
                let mut out = String::from("[");
                for (i, v) in bands.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&format!("{v:.4}"));
                }
                out.push(']');
                out
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_audio_control",
            Function::new(ctx.clone(), move |id: String, action: String, value: f64| {
                let audio = phone.audio();
                if audio.id() != id && action != "close" {
                    return;
                }
                match action.as_str() {
                    "play" | "resume" => audio.resume(),
                    "pause" => audio.pause(),
                    "toggle" => audio.toggle(),
                    "seek" => audio.seek(value),
                    "stop" => audio.stop(),
                    "close" => audio.close(),
                    _ => {}
                }
            })?,
        )?;
    }
    {
        let ui = ui.clone();
        let phone = phone.clone();
        let shared = shared.clone();
        globals.set(
            "__shrike_ui_picture",
            Function::new(
                ctx.clone(),
                move |id: String, file: String, args: Vec<f64>| {
                    let at = |i: usize| args.get(i).copied().unwrap_or(0.0);
                    draw_picture_image(
                        &ui,
                        &phone,
                        &shared,
                        &id,
                        &file,
                        at(0) as f32,
                        at(1) as f32,
                        at(2) as f32,
                        at(3) as f32,
                        at(4) as f32,
                        at(5).max(0.0) as u32,
                    );
                },
            )?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_http_request",
            Function::new(ctx.clone(), move |id: String, opts: String| -> String {
                let (http, cache_dir) = {
                    let s = shared.borrow();
                    let dir = s.ext_dir.as_ref().map(|d| {
                        d.parent()
                            .map(|p| p.join("textures").join("media").join("cache"))
                            .unwrap_or_else(|| d.join("cache"))
                    });
                    (s.http.clone(), dir)
                };
                match http.request(&id, &opts, cache_dir.as_deref()) {
                    Ok(()) => String::new(),
                    Err(e) => e,
                }
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_http_state",
            Function::new(ctx.clone(), move |id: String| -> String {
                let http = shared.borrow().http.clone();
                http.state_json(&id)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_http_text",
            Function::new(ctx.clone(), move |id: String| -> String {
                let http = shared.borrow().http.clone();
                http.text(&id)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_http_release",
            Function::new(ctx.clone(), move |id: String| {
                let http = shared.borrow().http.clone();
                http.release(&id);
            })?,
        )?;
    }
    ctx.eval::<Value, _>(SHIM)?;
    Ok(())
}
