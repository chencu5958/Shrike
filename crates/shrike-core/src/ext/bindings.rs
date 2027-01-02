//! The `__shrike_*` globals the shim calls into: every way JavaScript reaches
//! Core (logs, events, ui ops, phone, bus, http, ...).

use super::*;
use super::assets::{draw_picture_image, draw_video_image, resolve_asset, target};

thread_local! {
    /// Lines of the last flat layout (text of every wrapped line), and its
    /// error message.
    static LAYOUT_LINES: std::cell::RefCell<(Vec<String>, String)> =
        const { std::cell::RefCell::new((Vec::new(), String::new())) };
}

/// The extension whose code is running. While a phone app draws, `cur_ext`
/// is the app id: its extension is the one that registered it.
fn owner_ext(s: &Shared) -> String {
    let ext = s.cur_ext.clone();
    if s.net.contains_key(&ext) || s.secure_storage.contains(&ext) {
        return ext;
    }
    s.app_ext.get(&ext).cloned().unwrap_or(ext)
}

/// Install the `__shrike_*` globals and evaluate the shim into `ctx`.
pub(super) fn install(
    ctx: &rquickjs::Ctx<'_>,
    shared: &Rc<RefCell<Shared>>,
    ui: &SharedUi,
    phone: &Arc<PhoneShared>,
    apps: &Arc<crate::apps::Apps>,
    srk: &crate::srk::SrkShared,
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
            "__shrike_host_emit",
            Function::new(ctx.clone(), move |name: String, payload: String| {
                s.borrow_mut().emitted.push((name, payload));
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
        let s = shared.clone();
        globals.set(
            "__shrike_now",
            Function::new(ctx.clone(), move || -> f64 { s.borrow().clock_us() as f64 })?,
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
    // Per-extension fail-soft: a callback that throws is reported with its
    // extension (counted; DEGRADE_AFTER failures in a row put the extension
    // out of service), a clean call resets the count, and the shim asks
    // before calling a degraded extension again.
    {
        let s = shared.clone();
        globals.set(
            "__shrike_ext_error",
            Function::new(ctx.clone(), move |name: String, kind: String, message: String| {
                let mut s = s.borrow_mut();
                let lines = s.fail(&name, &kind, &message);
                s.logs.extend(lines);
            })?,
        )?;
    }
    {
        let s = shared.clone();
        globals.set(
            "__shrike_ext_ok",
            Function::new(ctx.clone(), move |name: String| {
                s.borrow_mut().ok(&name);
            })?,
        )?;
    }
    {
        let s = shared.clone();
        globals.set(
            "__shrike_ext_degraded",
            Function::new(ctx.clone(), move |name: String| -> bool {
                s.borrow().degraded(&name)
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
    // A whole frame of draw ops in one call (`shrike.ui.batch`): a flat list
    // of numbers with an op code in front of each op's arguments, plus the
    // texts in the order the text ops need them. One FFI call, one lock, one
    // Vec for the numbers — the per-op path allocates an array and a Vec and
    // takes the lock again for every single op.
    //
    // Codes: 0 rect (x y w h r g b a rounding), 1 outline (x y w h r g b a
    // rounding thickness), 2 line (x1 y1 x2 y2 r g b a thickness), 3
    // gradient (x y w h r0 g0 b0 a0 r1 g1 b1 a1 dir rounding), 4 clip (x y w
    // h), 5 unclip, 6 text (x y size r g b a align weight + next text), 7
    // text_max (x y size r g b a align weight maxWidth + next text), 8
    // picture (x y w h alpha maxSide + next two texts: id, file), 9 text
    // with letter spacing (x y size r g b a align weight maxWidth
    // letterSpacing + next text).
    {
        let ui = ui.clone();
        let phone = phone.clone();
        let shared = shared.clone();
        globals.set(
            "__shrike_ui_batch",
            Function::new(
                ctx.clone(),
                move |nums: Vec<f64>, texts: Vec<String>| {
                    let ui = target(&ui, &phone);
                    let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                    let n = nums.len();
                    let f = |i: usize| nums.get(i).copied().unwrap_or(0.0) as f32;
                    let mut i = 0usize;
                    let mut t = 0usize;
                    while i < n {
                        let code = nums[i] as i32;
                        i += 1;
                        match code {
                            0 if i + 9 <= n => {
                                frame.rect(
                                    f(i),
                                    f(i + 1),
                                    f(i + 2),
                                    f(i + 3),
                                    Color::rgba(f(i + 4), f(i + 5), f(i + 6), f(i + 7)),
                                    f(i + 8),
                                );
                                i += 9;
                            }
                            1 if i + 10 <= n => {
                                frame.rect_outline(
                                    f(i),
                                    f(i + 1),
                                    f(i + 2),
                                    f(i + 3),
                                    Color::rgba(f(i + 4), f(i + 5), f(i + 6), f(i + 7)),
                                    f(i + 8),
                                    f(i + 9),
                                );
                                i += 10;
                            }
                            2 if i + 9 <= n => {
                                frame.line(
                                    f(i),
                                    f(i + 1),
                                    f(i + 2),
                                    f(i + 3),
                                    Color::rgba(f(i + 4), f(i + 5), f(i + 6), f(i + 7)),
                                    f(i + 8),
                                );
                                i += 9;
                            }
                            3 if i + 14 <= n => {
                                frame.gradient_rect(
                                    f(i),
                                    f(i + 1),
                                    f(i + 2),
                                    f(i + 3),
                                    Color::rgba(f(i + 4), f(i + 5), f(i + 6), f(i + 7)),
                                    Color::rgba(f(i + 8), f(i + 9), f(i + 10), f(i + 11)),
                                    nums[i + 12] as i32,
                                    f(i + 13),
                                );
                                i += 14;
                            }
                            4 if i + 4 <= n => {
                                frame.push_clip(f(i), f(i + 1), f(i + 2), f(i + 3));
                                i += 4;
                            }
                            5 => frame.pop_clip(),
                            6 if i + 9 <= n => {
                                if let Some(text) = texts.get(t) {
                                    frame.text(
                                        f(i),
                                        f(i + 1),
                                        text.clone(),
                                        f(i + 2),
                                        Color::rgba(f(i + 3), f(i + 4), f(i + 5), f(i + 6)),
                                        nums[i + 7] as i32,
                                        nums[i + 8] as i32,
                                    );
                                }
                                t += 1;
                                i += 9;
                            }
                            7 if i + 10 <= n => {
                                if let Some(text) = texts.get(t) {
                                    frame.text_max(
                                        f(i),
                                        f(i + 1),
                                        text.clone(),
                                        f(i + 2),
                                        Color::rgba(f(i + 3), f(i + 4), f(i + 5), f(i + 6)),
                                        nums[i + 7] as i32,
                                        nums[i + 8] as i32,
                                        f(i + 9),
                                    );
                                }
                                t += 1;
                                i += 10;
                            }
                            8 if i + 6 <= n => {
                                if let (Some(id), Some(file)) = (texts.get(t), texts.get(t + 1)) {
                                    super::assets::picture_into(
                                        &mut frame,
                                        &shared,
                                        id,
                                        file,
                                        f(i),
                                        f(i + 1),
                                        f(i + 2),
                                        f(i + 3),
                                        f(i + 4),
                                        f(i + 5).max(0.0) as u32,
                                    );
                                }
                                t += 2;
                                i += 6;
                            }
                            9 if i + 11 <= n => {
                                if let Some(text) = texts.get(t) {
                                    frame.text_spaced(
                                        f(i),
                                        f(i + 1),
                                        text.clone(),
                                        f(i + 2),
                                        Color::rgba(f(i + 3), f(i + 4), f(i + 5), f(i + 6)),
                                        nums[i + 7] as i32,
                                        nums[i + 8] as i32,
                                        f(i + 9),
                                        f(i + 10),
                                    );
                                }
                                t += 1;
                                i += 11;
                            }
                            // A truncated or unknown op: stop (the rest of
                            // the buffer cannot be trusted to line up).
                            _ => break,
                        }
                    }
                },
            )?,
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
    // The kit's layout path: a flat number list in, a flat number list out
    // (no JSON on either side). `__shrike_ui_layout_flat` returns the
    // numbers (an error comes back as a single negative number and its
    // message is kept for `__shrike_ui_layout_lines`), and the lines are
    // taken with a second call.
    {
        globals.set(
            "__shrike_ui_layout_flat",
            Function::new(
                ctx.clone(),
                move |nums: Vec<f64>, texts: Vec<String>| -> Vec<f64> {
                    match shrike_layout::layout_flat::layout_flat(&nums, &texts) {
                        Ok((nums, lines)) => {
                            LAYOUT_LINES.with(|c| *c.borrow_mut() = (lines, String::new()));
                            nums
                        }
                        Err(e) => {
                            LAYOUT_LINES.with(|c| *c.borrow_mut() = (Vec::new(), e));
                            vec![-1.0]
                        }
                    }
                },
            )?,
        )?;
        globals.set(
            "__shrike_ui_layout_lines",
            Function::new(ctx.clone(), move || -> Vec<String> {
                LAYOUT_LINES.with(|c| {
                    let mut c = c.borrow_mut();
                    let (lines, _) = &mut *c;
                    let out = std::mem::take(lines);
                    let _ = c;
                    out
                })
            })?,
        )?;
        globals.set(
            "__shrike_ui_layout_error",
            Function::new(ctx.clone(), move || -> String {
                LAYOUT_LINES.with(|c| std::mem::take(&mut c.borrow_mut().1))
            })?,
        )?;
    }
    // The retained node tree: `shrike.ui.patch(nums, texts)`. Returns the
    // ids of the nodes the batch created (see `ui::tree::apply`).
    {
        let ui = ui.clone();
        let phone = phone.clone();
        globals.set(
            "__shrike_ui_patch",
            Function::new(
                ctx.clone(),
                move |nums: Vec<f64>, texts: Vec<String>| -> Vec<f64> {
                    let ui = target(&ui, &phone);
                    let mut frame = ui.lock().unwrap_or_else(|e| e.into_inner());
                    crate::ui::tree::apply(&mut frame.tree, &nums, &texts)
                },
            )?,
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
            "__shrike_phone_tile_tapped",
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
        let shared = shared.clone();
        globals.set(
            "__shrike_phone_app",
            Function::new(
                ctx.clone(),
                move |id: String, label: String, keys: Option<Vec<i32>>, icon: Option<String>| {
                    let owner = shared.borrow().cur_ext.clone();
                    shared.borrow_mut().app_ext.insert(id.clone(), owner);
                    // The tile icon: a picture file from the extension's own
                    // `assets/` folder (`{ icon: "icon.png" }`), decoded once
                    // here and handed to the host with the tile.
                    let icon = icon.and_then(|file| {
                        let path = resolve_asset(&shared.borrow(), &file)?;
                        match crate::media::picture::decode_rgba(&path, 128) {
                            Ok((width, height, rgba)) => Some(crate::phone::TileIcon {
                                width,
                                height,
                                rgba,
                            }),
                            Err(e) => {
                                shared
                                    .borrow_mut()
                                    .logs
                                    .push(format!("tile icon {file}: {e}"));
                                None
                            }
                        }
                    });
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
                    apps.add_app_with_icon(&id, &label, keys, icon);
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
                let mut frame = glass.glass.lock().unwrap_or_else(|e| e.into_inner());
                // What the app has drawn this tick: the frame being built
                // (the published one when no frame is being built).
                frame.cmds_mut().len() as f64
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
    // --- SRK modules (native capabilities registered by the host adapter) --
    // `shrike.srk` is built from this manifest: module id -> function names.
    // Core exposes nothing else of a module, and every call is checked
    // against the permissions the module declared (see `crate::srk`).
    {
        let srk = srk.clone();
        globals.set(
            "__shrike_srk_modules",
            Function::new(ctx.clone(), move || -> String {
                srk.with(|reg| reg.manifest_json())
                    .unwrap_or_else(|| "[]".to_string())
            })?,
        )?;
    }
    {
        let srk = srk.clone();
        let shared = shared.clone();
        let phone = phone.clone();
        let ui = ui.clone();
        let apps = apps.clone();
        globals.set(
            "__shrike_srk_call",
            Function::new(
                ctx.clone(),
                move |id: String, func: String, args: String| -> String {
                    // The caller's asset scope (the extension whose code is
                    // running) and the game clock the module sees.
                    let (assets, now, game) = {
                        let s = shared.borrow();
                        let assets = s
                            .ext_dir
                            .clone()
                            .map(|root| (root, s.cur_ext.clone()));
                        (assets, s.clock_us() as f64 / 1_000_000.0, s.game)
                    };
                    // The game operations of the tick in progress (valid for
                    // as long as the tick runs; `None` outside one).
                    let game = game.map(|p| unsafe { &mut *p });
                    let mut logs = Vec::new();
                    let called = srk.with(|reg| {
                        reg.call(
                            &id,
                            &func,
                            &args,
                            &phone,
                            &ui,
                            assets,
                            now,
                            apps.paused(),
                            game,
                            &mut logs,
                        )
                    });
                    if called.is_none() {
                        // A module call re-entered Core: refuse instead of
                        // deadlocking on the registry this thread already holds.
                        logs.push("call refused: the registry is already in use on this thread".to_string());
                    }
                    let out = called.unwrap_or_default();
                    if !logs.is_empty() {
                        // Same prefix the tick side gives them (`srk: ...`).
                        let lines = logs.into_iter().map(|l| format!("srk: {l}"));
                        shared.borrow_mut().logs.extend(lines);
                    }
                    out
                },
            )?,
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
            "__shrike_game_clock",
            Function::new(ctx.clone(), move || -> String {
                match s.borrow().game_time {
                    Some(t) => format!(
                        r#"{{"hour":{},"minute":{},"second":{},"day":{},"month":{},"year":{},"weekday":{}}}"#,
                        t.hour, t.minute, t.second, t.day, t.month, t.year, t.weekday
                    ),
                    None => String::new(),
                }
            })?,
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
            "__shrike_ui_video_frame",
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
        globals.set(
            "__shrike_phone_audio",
            Function::new(ctx.clone(), move |ext: String, id: String, file: String| -> String {
                let Some(path) = resolve_asset(&shared.borrow(), &file) else {
                    return String::new();
                };
                // Each extension has its own track: one owner's song never
                // replaces another's.
                match phone.audio_for(&ext).open(&id, &path) {
                    Some(duration) => format!("{{\"duration\":{duration}}}"),
                    None => String::new(),
                }
            })?,
        )?;
    }
    {
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_audio_state",
            Function::new(ctx.clone(), move |ext: String, id: String| -> String {
                let Some(audio) = phone.track(&ext) else {
                    return String::new();
                };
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
            Function::new(ctx.clone(), move |ext: String, id: String, count: f64| -> String {
                let Some(audio) = phone.track(&ext) else {
                    return String::new();
                };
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
            Function::new(ctx.clone(), move |ext: String, id: String, action: String, value: f64| {
                let Some(audio) = phone.track(&ext) else {
                    return;
                };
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
        let phone = phone.clone();
        globals.set(
            "__shrike_phone_audio_radio",
            Function::new(
                ctx.clone(),
                move |ext: String,
                      id: String,
                      on: f64,
                      title: Option<String>,
                      artist: Option<String>|
                 -> String {
                    let Some(audio) = phone.track(&ext) else {
                        return "{\"ok\":false,\"error\":\"no audio track\"}".to_string();
                    };
                    if audio.id() != id {
                        return "{\"ok\":false,\"error\":\"not the open track\"}".to_string();
                    }
                    if (1.5..2.5).contains(&on) {
                        // Status only (2): no route change.
                        return format!(
                            "{{\"ok\":true,\"radio\":{},\"status\":{}}}",
                            audio.radio_routed(),
                            crate::media::radio_inject::status_json()
                        );
                    }
                    crate::media::radio_inject::set_now_playing_text(
                        title.as_deref().unwrap_or("").trim(),
                        artist.as_deref().unwrap_or("").trim(),
                    );
                    match audio.set_radio_route(on != 0.0) {
                        Ok(active) => format!(
                            "{{\"ok\":true,\"radio\":{active},\"status\":{}}}",
                            crate::media::radio_inject::status_json()
                        ),
                        Err(e) => format!("{{\"ok\":false,\"error\":{e:?}}}"),
                    }
                },
            )?,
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
                move |id: String, file: String, args: Vec<f64>| -> bool {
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
                    )
                },
            )?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_http_request",
            Function::new(ctx.clone(), move |id: String, opts: String| -> String {
                let (http, cache_dir, ext, policy, policy_ext) = {
                    let s = shared.borrow();
                    let dir = s.ext_dir.as_ref().map(|d| {
                        d.parent()
                            .map(|p| p.join("textures").join("media").join("cache"))
                            .unwrap_or_else(|| d.join("cache"))
                    });
                    let ext = s.cur_ext.clone();
                    let owner = owner_ext(&s);
                    let policy = s.net.get(&owner).cloned().unwrap_or_default();
                    (s.http.clone(), dir, ext, policy, owner)
                };
                match http.request(&policy_ext, &id, &opts, cache_dir.as_deref(), &policy) {
                    Ok(line) => {
                        // Audit trail: who asked for what, in the extension log.
                        shared.borrow_mut().logs.push(format!("ext {ext} http: {line}"));
                        String::new()
                    }
                    Err(e) => {
                        shared
                            .borrow_mut()
                            .logs
                            .push(format!("ext {ext} http: refused: {e}"));
                        e
                    }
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
    // Animations: `@shrike/ui`'s animate / animateTo hand over the numbers
    // once, then ask for the value every frame. The easing curve and the
    // pass / loop bookkeeping run here, not in QuickJS.
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_new",
            Function::new(
                ctx.clone(),
                move |from: f64,
                      to: f64,
                      duration: f64,
                      delay: f64,
                      ease: String,
                      loops: f64,
                      alternate: bool|
                      -> f64 {
                    let mut s = shared.borrow_mut();
                    if s.anims.len() >= 1024 {
                        s.anims.retain(|_, tw| !tw.done());
                    }
                    s.next_anim = s.next_anim.wrapping_add(1);
                    let id = s.next_anim;
                    s.anims.insert(
                        id,
                        crate::anim::Tween::new(from, to, duration, delay, &ease, loops, alternate),
                    );
                    id as f64
                },
            )?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_tick",
            Function::new(ctx.clone(), move |id: f64, dt: f64| -> f64 {
                let mut s = shared.borrow_mut();
                let now_ms = s.clock_us() as f64 / 1000.0;
                let Some(tw) = s.anims.get_mut(&(id as u32)) else {
                    return 0.0;
                };
                if dt < 0.0 {
                    tw.tick_clock(now_ms)
                } else {
                    tw.tick(dt)
                }
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_value",
            Function::new(ctx.clone(), move |id: f64| -> f64 {
                shared
                    .borrow()
                    .anims
                    .get(&(id as u32))
                    .map(|tw| tw.value())
                    .unwrap_or(0.0)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_t",
            Function::new(ctx.clone(), move |id: f64| -> f64 {
                shared
                    .borrow()
                    .anims
                    .get(&(id as u32))
                    .map(|tw| tw.t())
                    .unwrap_or(0.0)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_done",
            Function::new(ctx.clone(), move |id: f64| -> bool {
                shared
                    .borrow()
                    .anims
                    .get(&(id as u32))
                    .map(|tw| tw.done())
                    .unwrap_or(true)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_seek",
            Function::new(ctx.clone(), move |id: f64, t: f64| {
                if let Some(tw) = shared.borrow_mut().anims.get_mut(&(id as u32)) {
                    tw.seek(t);
                }
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_restart",
            Function::new(ctx.clone(), move |id: f64| {
                if let Some(tw) = shared.borrow_mut().anims.get_mut(&(id as u32)) {
                    tw.restart();
                }
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_pause",
            Function::new(ctx.clone(), move |id: f64, paused: bool| {
                if let Some(tw) = shared.borrow_mut().anims.get_mut(&(id as u32)) {
                    tw.set_paused(paused);
                }
            })?,
        )?;
    }
    {
        globals.set(
            "__shrike_anim_ease",
            Function::new(ctx.clone(), move |name: String, t: f64| -> f64 {
                crate::anim::ease(&name, t)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_cancel",
            Function::new(ctx.clone(), move |id: f64| {
                if let Some(tw) = shared.borrow_mut().anims.get_mut(&(id as u32)) {
                    tw.cancel();
                }
            })?,
        )?;
    }
    // Keyed transition (`shrike.anim.to`): one tween per key, retargeted from
    // wherever it is when the target changes.
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_to",
            Function::new(ctx.clone(), move |key: String, to: f64, opts: String| -> f64 {
                let o = crate::anim::Opts::parse(&opts);
                let mut s = shared.borrow_mut();
                if let Some(&(id, target)) = s.transitions.get(&key) {
                    if target == to {
                        return id as f64;
                    }
                    let start = s.anims.get(&id).map(|tw| tw.value()).unwrap_or(o.from);
                    if let Some(tw) = s.anims.get_mut(&id) {
                        *tw = o.tween(start, to, o.delay);
                    }
                    s.transitions.insert(key, (id, to));
                    return id as f64;
                }
                if s.anims.len() >= 1024 {
                    s.anims.retain(|_, tw| !tw.done());
                }
                s.next_anim = s.next_anim.wrapping_add(1);
                let id = s.next_anim;
                s.anims.insert(id, o.tween(o.from, to, o.delay));
                s.transitions.insert(key, (id, to));
                id as f64
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_forget",
            Function::new(ctx.clone(), move |key: String| {
                let mut s = shared.borrow_mut();
                let gone: Vec<(u32, f64)> = if key.is_empty() {
                    s.transitions.drain().map(|(_, v)| v).collect()
                } else {
                    s.transitions.remove(&key).into_iter().collect()
                };
                for (id, _) in gone {
                    if let Some(tw) = s.anims.get_mut(&id) {
                        tw.cancel();
                    }
                }
            })?,
        )?;
    }
    // Staggered tweens (`shrike.anim.stagger`): one per item, each starting
    // `each` ms after the one before. Returns their ids as "a,b,c".
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_stagger",
            Function::new(
                ctx.clone(),
                move |from: f64, to: f64, count: f64, opts: String| -> String {
                    let o = crate::anim::Opts::parse(&opts);
                    let mut s = shared.borrow_mut();
                    if s.anims.len() >= 1024 {
                        s.anims.retain(|_, tw| !tw.done());
                    }
                    let n = if count.is_finite() { count.max(0.0).floor() as u32 } else { 0 };
                    let mut ids = Vec::with_capacity(n as usize);
                    for i in 0..n {
                        s.next_anim = s.next_anim.wrapping_add(1);
                        let id = s.next_anim;
                        s.anims.insert(id, o.tween(from, to, o.delay + i as f64 * o.each));
                        ids.push(id.to_string());
                    }
                    ids.join(",")
                },
            )?,
        )?;
    }
    // Timelines (`shrike.anim.sequence`): the tweens of "a,b,c" run one after
    // another.
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_seq_new",
            Function::new(ctx.clone(), move |ids: String| -> f64 {
                let list: Vec<u32> = ids
                    .split(',')
                    .filter_map(|p| p.trim().parse::<u32>().ok())
                    .collect();
                let mut s = shared.borrow_mut();
                s.next_seq = s.next_seq.wrapping_add(1);
                let id = s.next_seq;
                s.sequences.insert(id, crate::anim::Sequence::new(list));
                id as f64
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_seq_tick",
            Function::new(ctx.clone(), move |id: f64, dt: f64| {
                let mut s = shared.borrow_mut();
                let now_ms = s.clock_us() as f64 / 1000.0;
                let s = &mut *s;
                if let Some(seq) = s.sequences.get_mut(&(id as u32)) {
                    if dt < 0.0 {
                        seq.tick_clock(&mut s.anims, now_ms);
                    } else {
                        seq.tick(&mut s.anims, dt);
                    }
                }
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_seq_done",
            Function::new(ctx.clone(), move |id: f64| -> bool {
                shared
                    .borrow()
                    .sequences
                    .get(&(id as u32))
                    .map(|seq| seq.done())
                    .unwrap_or(true)
            })?,
        )?;
    }
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_anim_seq_cancel",
            Function::new(ctx.clone(), move |id: f64| {
                let mut s = shared.borrow_mut();
                let s = &mut *s;
                if let Some(seq) = s.sequences.get_mut(&(id as u32)) {
                    seq.cancel(&mut s.anims);
                }
            })?,
        )?;
    }
    // Run the promise jobs an extension callback queued while that extension
    // is still the current one: a continuation that calls
    // `shrike.http.fetch` must be attributed to its own extension, not to
    // whichever one happened to run last.
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_jobs",
            Function::new(ctx.clone(), move |ctx: rquickjs::Ctx<'_>| {
                drain(&ctx, &shared);
            })?,
        )?;
    }
    // `shrike.storage`: plain and DPAPI-sealed key/value namespaces per
    // extension. One entry point returning a JSON envelope:
    //   {"ok":true,"value":...} or {"ok":false,"error":"..."}
    // op: "get" | "set" | "remove" | "keys" | "clear" | "allowed".
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_storage",
            Function::new(
                ctx.clone(),
                move |op: String, secure: bool, key: String, value: String| -> String {
                    fn reply(ok: bool, value: crate::json::Json, error: String) -> String {
                        let mut map = std::collections::BTreeMap::new();
                        if ok {
                            map.insert("ok".to_string(), crate::json::Json::Bool(true));
                            map.insert("value".to_string(), value);
                        } else {
                            map.insert("ok".to_string(), crate::json::Json::Bool(false));
                            map.insert("error".to_string(), crate::json::Json::Str(error));
                        }
                        crate::json::stringify(&crate::json::Json::Object(map))
                    }
                    let s = shared.borrow();
                    let owner = owner_ext(&s);
                    let allowed = !secure || s.secure_storage.contains(&owner);
                    if op == "allowed" {
                        return reply(true, crate::json::Json::Bool(allowed), String::new());
                    }
                    if !allowed {
                        return reply(
                            false,
                            crate::json::Json::Null,
                            "secure storage is not allowed (add \"storage\": {\"secure\": true} to shrike.ext.json)".to_string(),
                        );
                    }
                    match op.as_str() {
                        "get" => match s.storage.get(&owner, secure, &key) {
                            Ok(Some(text)) => reply(
                                true,
                                crate::json::parse(&text).unwrap_or(crate::json::Json::Null),
                                String::new(),
                            ),
                            Ok(None) => reply(true, crate::json::Json::Null, String::new()),
                            Err(e) => reply(false, crate::json::Json::Null, e),
                        },
                        "set" => match s.storage.set(&owner, secure, &key, &value) {
                            Ok(()) => reply(true, crate::json::Json::Null, String::new()),
                            Err(e) => reply(false, crate::json::Json::Null, e),
                        },
                        "remove" => match s.storage.remove(&owner, secure, &key) {
                            Ok(had) => reply(true, crate::json::Json::Bool(had), String::new()),
                            Err(e) => reply(false, crate::json::Json::Null, e),
                        },
                        "keys" => match s.storage.keys(&owner, secure) {
                            Ok(keys) => reply(
                                true,
                                crate::json::Json::Array(
                                    keys.into_iter().map(crate::json::Json::Str).collect(),
                                ),
                                String::new(),
                            ),
                            Err(e) => reply(false, crate::json::Json::Null, e),
                        },
                        "clear" => match s.storage.clear(&owner, secure) {
                            Ok(()) => reply(true, crate::json::Json::Null, String::new()),
                            Err(e) => reply(false, crate::json::Json::Null, e),
                        },
                        other => reply(
                            false,
                            crate::json::Json::Null,
                            format!("unknown storage op: {other}"),
                        ),
                    }
                },
            )?,
        )?;
    }
    // `shrike.host.openUrl`: hand an http(s) URL to the host adapter, which
    // opens it in the player's default browser.
    {
        let shared = shared.clone();
        globals.set(
            "__shrike_host_open_url",
            Function::new(ctx.clone(), move |url: String| -> bool {
                let url = url.trim().to_string();
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    shared
                        .borrow_mut()
                        .logs
                        .push(format!("host.openUrl: only http/https URLs: {url}"));
                    return false;
                }
                // Queued: Core opens it after the tick (the launch blocks).
                shared.borrow_mut().open_urls.push(url);
                true
            })?,
        )?;
    }
    ctx.eval::<Value, _>(SHIM)?;
    Ok(())
}
