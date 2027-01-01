//! shrike-preview: run the shipped extension bundles in the real Core
//! runtime — the same QuickJS runtime, native bindings and CPU rasterizer
//! the game runs — and show the phone screen in a window. No game needed.
//!
//! This is a debugging/preview tool, not a second runtime: the bundles, the
//! shim, the layout and the rasterizer are the production code paths, so
//! what renders here is what the 3D phone glass shows in-game.f
//!
//! Usage:
//!   shrike-preview [--ext <packages/shrike/extensions>] [--lang zh-CN]
//!                  [--scale 0.75] [--quiet]
//!   shrike-preview --dump <frames> [--out <dir>]   (headless smoke test,
//!                                                   writes PPM frames)
//!
//! Window: click = in-app tap (or launch a tile on the preview home),
//! 1..9 = launch the n-th app, Esc = close the app screen,
//! arrows/Enter = the app's own D-pad keys, every other key is held down for
//! the app's SRK module (`keys()` for the edges).

use shrike_core::api::{Capabilities, GameLanguage, GameTime, Host, PhoneState};
use shrike_core::engine::Engine;
use shrike_core::phone::{GLASS_H, GLASS_W};
use shrike_core::raster;
use shrike_core::ui::{Color, DrawCmd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

// ---------------------------------------------------------------------------
// Host: a tiny stand-in for the game. The phone is always open, tiles are a
// simple list, taps are queued by the window's click handler.
// ---------------------------------------------------------------------------

struct PreviewHost {
    tiles: Vec<(String, String)>,
    taps: Vec<(String, u32)>,
    language: Option<GameLanguage>,
    data_dir: PathBuf,
}

impl PreviewHost {
    fn new(lang: &str, data_dir: PathBuf) -> Self {
        Self {
            tiles: Vec::new(),
            taps: Vec::new(),
            language: Some(GameLanguage {
                tag: lang.to_string(),
            }),
            data_dir,
        }
    }

    fn tile_labels(&self) -> Vec<(String, String)> {
        self.tiles.clone()
    }

    /// The player clicked the home tile `name`.
    fn tap_tile(&mut self, name: &str) {
        match self.taps.iter_mut().find(|(n, _)| n == name) {
            Some((_, n)) => *n += 1,
            None => self.taps.push((name.to_string(), 1)),
        }
    }
}

impl Host for PreviewHost {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_invoke: false,
            storage: true,
            ..Default::default()
        }
    }

    fn phone_state(&self) -> PhoneState {
        PhoneState {
            open: true,
            rect: [0.775, 0.445, 0.175, 0.485],
        }
    }

    fn phone_tile_add(
        &mut self,
        name: &str,
        label: &str,
        _icon: Option<&shrike_core::phone::TileIcon>,
    ) -> bool {
        if !self.tiles.iter().any(|(n, _)| n == name) {
            self.tiles.push((name.to_string(), label.to_string()));
        }
        true
    }

    fn phone_tile_poll(&mut self, name: &str) -> u32 {
        match self.taps.iter_mut().find(|(n, _)| n == name) {
            Some((_, n)) => std::mem::take(n),
            None => 0,
        }
    }

    fn language(&self) -> Option<GameLanguage> {
        self.language.clone()
    }

    fn game_time(&self) -> Option<GameTime> {
        // A fixed clock: 2019-09-28 09:16:52, like the clock demo page.
        Some(GameTime {
            hour: 9,
            minute: 16,
            second: 52,
            day: 28,
            month: 9,
            year: 2019,
            weekday: 6,
        })
    }

    fn data_dir(&self) -> Option<PathBuf> {
        Some(self.data_dir.clone())
    }

}

// ---------------------------------------------------------------------------
// Preview home: the game's native phone shell does not exist here, so the
// tool draws its own tile grid with the same rasterizer.
// ---------------------------------------------------------------------------

struct TileRect {
    name: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn tile_rects(count: usize) -> Vec<TileRect> {
    let (cw, ch, gap, x0, y0) = (190.0, 170.0, 24.0, 36.0, 170.0);
    let mut out = Vec::new();
    for i in 0..count {
        let col = i % 3;
        let row = i / 3;
        out.push(TileRect {
            name: String::new(),
            x: x0 + (cw + gap) * col as f32,
            y: y0 + (ch + gap) * row as f32,
            w: cw,
            h: ch,
        });
    }
    out
}

fn home_cmds(tiles: &[(String, String)], active_hint: &str) -> Vec<DrawCmd> {
    let dark = Color::rgba(0.06, 0.07, 0.10, 1.0);
    let card = Color::rgba(0.11, 0.13, 0.18, 1.0);
    let white = Color::rgba(0.92, 0.94, 0.98, 1.0);
    let gray = Color::rgba(0.62, 0.67, 0.76, 1.0);
    let accent = Color::rgba(0.49, 0.77, 1.0, 1.0);
    let mut c = vec![
        DrawCmd::Rect { x: 0.0, y: 0.0, w: GLASS_W as f32, h: GLASS_H as f32, color: dark, rounding: 0.0 },
        DrawCmd::Text {
            x: 36.0,
            y: 58.0,
            text: "Shrike Preview".into(),
            size_px: 38.0,
            color: white,
            align: 0,
            weight: 2,
            max_width: 0.0,
            letter_spacing: 0.0,
        },
        DrawCmd::Text {
            x: 36.0,
            y: 118.0,
            text: format!("{active_hint}click a tile · 1-9 · Esc back"),
            size_px: 19.0,
            color: gray,
            align: 0,
            weight: 0,
            max_width: 0.0,
            letter_spacing: 0.0,
        },
    ];
    let rects = tile_rects(tiles.len());
    for (i, (name, label)) in tiles.iter().enumerate() {
        let Some(r) = rects.get(i) else { break };
        let _ = name;
        c.push(DrawCmd::Rect {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            color: card,
            rounding: 16.0,
        });
        c.push(DrawCmd::Text {
            x: r.x + r.w / 2.0,
            y: r.y + 66.0,
            text: (i + 1).to_string(),
            size_px: 34.0,
            color: accent,
            align: 1,
            weight: 2,
            max_width: 0.0,
            letter_spacing: 0.0,
        });
        c.push(DrawCmd::Text {
            x: r.x + r.w / 2.0,
            y: r.y + 122.0,
            text: label.clone(),
            size_px: 20.0,
            color: white,
            align: 1,
            weight: 0,
            max_width: r.w - 16.0,
            letter_spacing: 0.0,
        });
    }
    c
}

fn home_tile_at(tiles: &[(String, String)], gx: f32, gy: f32) -> Option<String> {
    let rects = tile_rects(tiles.len());
    for (i, (name, _)) in tiles.iter().enumerate() {
        let Some(r) = rects.get(i) else { break };
        if gx >= r.x && gx <= r.x + r.w && gy >= r.y && gy <= r.y + r.h {
            return Some(name.clone());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Render: the active app's screen from the glass frame (the real production
// path), or the preview home when no app is up.
// ---------------------------------------------------------------------------

fn render_frame(engine: &mut Engine<PreviewHost>, buf: &mut Vec<u8>) -> Vec<u8> {
    let glass = engine.phone_glass();
    let active = engine.phone_active().is_some();
    let frame = glass.lock().unwrap_or_else(|e| e.into_inner());
    if active {
        raster::render_into(&frame.cmds, &frame.images, GLASS_W as u32, GLASS_H as u32, buf);
    } else {
        let tiles = engine.host().tile_labels();
        let cmds = home_cmds(&tiles, "");
        raster::render_into(&cmds, &frame.images, GLASS_W as u32, GLASS_H as u32, buf);
    }
    buf.clone()
}

fn write_ppm(path: &Path, rgba: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{} {}\n255\n", GLASS_W, GLASS_H)?;
    for px in rgba.chunks_exact(4) {
        f.write_all(&px[0..3])?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Input shared with the window procedure.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Input {
    /// Click at glass coordinates.
    Tap(f32, f32),
    /// Win32 virtual-key code pressed.
    Key(u32),
    /// Win32 virtual-key code released.
    KeyUp(u32),
}

static SHARED: Mutex<Option<Arc<Mutex<Shared>>>> = Mutex::new(None);

struct Shared {
    /// Blit-ready frame in BGRA byte order (StretchDIBits layout).
    rgba: Vec<u8>,
    scale: f32,
    input: Vec<Input>,
    /// Frame-rate line drawn over the frame (`""`: nothing).
    hud: String,
    /// The HUD font, created once by the loop (an `HFONT` as a usize: the
    /// window procedure is the only place it is used).
    hud_font: usize,
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

struct Args {
    ext: PathBuf,
    lang: String,
    scale: f32,
    quiet: bool,
    dump: Option<u32>,
    out: PathBuf,
    /// Launch the n-th tile at startup (dump mode / automation).
    launch: Option<usize>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        ext: find_ext_dir().unwrap_or_else(|| PathBuf::from("packages/shrike/extensions")),
        lang: "zh-CN".into(),
        scale: 0.0, // 0 = fit the primary screen height

        quiet: false,
        dump: None,
        out: PathBuf::from("preview-dump"),
        launch: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--ext" => a.ext = it.next().ok_or("--ext needs a value")?.into(),
            "--lang" => a.lang = it.next().ok_or("--lang needs a value")?,
            "--scale" => {
                a.scale = it
                    .next()
                    .ok_or("--scale needs a value")?
                    .parse::<f32>()
                    .map_err(|_| "--scale needs a number")?
                    .clamp(0.2, 2.0);
            }
            "--dump" => {
                a.dump = Some(
                    it.next()
                        .ok_or("--dump needs a frame count")?
                        .parse::<u32>()
                        .map_err(|_| "--dump needs a number")?,
                );
            }
            "--out" => a.out = it.next().ok_or("--out needs a value")?.into(),
            "--quiet" => a.quiet = true,
            "--launch" => {
                a.launch = Some(
                    it.next()
                        .ok_or("--launch needs a tile number")?
                        .parse::<usize>()
                        .map_err(|_| "--launch needs a number")?,
                );
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

/// Find the packages dir by walking up from the working directory and the
/// exe's own directory: double-clicking the exe must work too, not only
/// running it from the repo root.
fn find_ext_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));
    for start in [std::env::current_dir().ok(), exe_dir].into_iter().flatten() {
        for dir in start.ancestors() {
            let candidate = dir.join("packages/shrike/extensions");
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The CJK fallback the uniapi bridge loads in-game (`HarmonyOS Sans SC`).
fn load_cjk(ext_dir: &Path) {
    let fonts = ext_dir
        .parent()
        .map(|p| p.join("textures/media/fonts"))
        .unwrap_or_else(|| PathBuf::from("textures/media/fonts"));
    let canonical = fonts.join("HarmonyOS_Sans_SC.ttf");
    let face = if canonical.is_file() {
        canonical
    } else {
        let mut first = None;
        if let Ok(rd) = std::fs::read_dir(&fonts) {
            for e in rd.flatten() {
                let p = e.path();
                if matches!(p.extension().and_then(|e| e.to_str()), Some("ttf" | "otf")) {
                    first = Some(p);
                    break;
                }
            }
        }
        match first {
            Some(p) => p,
            None => return,
        }
    };
    let ok = shrike_core::font::load_fallback(&face);
    println!("cjk font: {} ({})", face.display(), if ok { "loaded" } else { "FAILED" });
}

fn boot_engine(args: &Args) -> Result<Engine<PreviewHost>, String> {
    let ext_dir = args.ext.canonicalize().map_err(|e| {
        format!(
            "extensions dir {} not found ({e}) — pass --ext <packages/shrike/extensions>",
            args.ext.display()
        )
    })?;
    load_cjk(&ext_dir);
    let data = ext_dir
        .parent()
        .map(|p| p.join("preview-data"))
        .unwrap_or_else(|| PathBuf::from("preview-data"));
    std::fs::create_dir_all(&data).ok();
    let mut engine = Engine::new(PreviewHost::new(&args.lang, data));
    // SRK modules are DLLs in the package's `modules/` folder: Core loads and
    // audits them itself when the extensions are loaded.
    let loaded = engine.load_extensions_dir(&ext_dir);
    let mut events = engine.take_events();
    for line in &events {
        println!("{line}");
    }
    events.clear();
    println!(
        "extensions: {loaded} loaded from {}",
        ext_dir.display()
    );
    Ok(engine)
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n\nsee the module docs for usage");
            wait_before_exit();
        }
    };

    let mut engine = match boot_engine(&args) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            wait_before_exit();
        }
    };

    match args.dump {
        Some(frames) => dump(&mut engine, &args, frames),
        None => windowed(&mut engine, &args),
    }
}

/// A double-clicked exe's console closes instantly on an error; keep it up
/// so the message is readable.
fn wait_before_exit() -> ! {
    eprintln!("\npress Enter to close...");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    std::process::exit(1);
}

fn drain_events(engine: &mut Engine<PreviewHost>, quiet: bool) {
    if quiet {
        engine.take_events();
        return;
    }
    for line in engine.take_events() {
        println!("{line}");
    }
}

/// Headless smoke test: run `frames` ticks, write PPM frames.
fn dump(engine: &mut Engine<PreviewHost>, args: &Args, frames: u32) {
    std::fs::create_dir_all(&args.out).ok();
    let mut buf = Vec::new();
    let mut launched = 0u32;
    for i in 0..frames {
        engine.tick(1.0 / 60.0);
        // The tiles register on the first tick (the host accepts them); a
        // launch lands on the second.
        if i == 0 {
            drain_events(engine, args.quiet);
            continue;
        }
        if launched == 0 {
            launched = 1;
            if let Some(n) = args.launch {
                let tiles = engine.host().tile_labels();
                if let Some((name, _)) = tiles.get(n.saturating_sub(1)) {
                    engine.host_mut().tap_tile(name);
                } else {
                    eprintln!("--launch {n}: no such tile ({} tiles)", tiles.len());
                }
            }
        }
        drain_events(engine, args.quiet);
        let rgba = render_frame(engine, &mut buf);
        let path = args.out.join(format!("frame_{:04}.ppm", i + 1));
        if let Err(e) = write_ppm(&path, &rgba) {
            eprintln!("write {} failed: {e}", path.display());
            std::process::exit(1);
        }
    }
    println!("dumped {frames} frame(s) to {}", args.out.display());
}

#[cfg(windows)]
mod win {
    use super::{Input, Shared, GLASS_H, GLASS_W};
    use std::sync::{Arc, Mutex};
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, EndPaint, InvalidateRect, SelectObject, SetBkColor, SetBkMode,
        SetStretchBltMode, SetTextColor, StretchDIBits, TextOutW, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, CLIP_DEFAULT_PRECIS, COLORONCOLOR, DEFAULT_CHARSET, DIB_RGB_COLORS, FF_DONTCARE, HFONT, HGDIOBJ,
        OPAQUE, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect,
        GetSystemMetrics, PeekMessageW,
        PostQuitMessage, RegisterClassExW, SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
        CW_USEDEFAULT, MSG, PM_REMOVE, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_KEYDOWN, WM_KEYUP,
        WM_DESTROY, WM_LBUTTONDOWN, WM_PAINT, WM_QUIT, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
        WS_VISIBLE,
    };

    pub const K_BACK: u32 = 0x08;
    pub const K_LEFT: u32 = 0x25;
    pub const K_UP: u32 = 0x26;
    pub const K_RIGHT: u32 = 0x27;
    pub const K_DOWN: u32 = 0x28;
    pub const K_ESC: u32 = VK_ESCAPE.0 as u32;
    pub const K_RETURN: u32 = VK_RETURN.0 as u32;

    // 1 ms timer resolution: the loop paces frames to a 60 fps deadline, and
    // the default 15.6 ms tick made every Sleep overshoot it.
    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn timeBeginPeriod(uperiod: u32) -> u32;
        pub fn timeEndPeriod(uperiod: u32) -> u32;
    }

    /// The rendered frame + the input queue, shared between the window
    /// procedure and the main loop.
    pub static SHARED: Mutex<Option<Arc<Mutex<Shared>>>> = Mutex::new(None);

    /// The HUD font (the frame-rate line): small, bold, monospaced.
    pub fn create_hud_font() -> HFONT {
        unsafe {
            CreateFontW(
                -15,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                FF_DONTCARE.0 as u32,
                w!("Consolas"),
            )
        }
    }

    /// The window title (the frame-rate line rides along).
    pub fn set_title(hwnd: HWND, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = SetWindowTextW(hwnd, windows::core::PCWSTR::from_raw(wide.as_ptr()));
        }
    }

    /// The window procedure. NOTE: every arm must be a real constant — a
    /// bare identifier in a match pattern silently becomes a NEW BINDING
    /// that matches ANY message (the WM_PAINT/WM_DESTROY flash-close bug).
    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as u16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i32;
                if let Some(shared) = SHARED.lock().unwrap().as_ref() {
                    let mut s = shared.lock().unwrap();
                    let gx = x as f32 / s.scale;
                    let gy = y as f32 / s.scale;
                    if (0.0..GLASS_W as f32).contains(&gx)
                        && (0.0..GLASS_H as f32).contains(&gy)
                    {
                        s.input.push(Input::Tap(gx, gy));
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if let Some(shared) = SHARED.lock().unwrap().as_ref() {
                    shared
                        .lock()
                        .unwrap()
                        .input
                        .push(Input::Key(wparam.0 as u32));
                }
                LRESULT(0)
            }
            WM_KEYUP => {
                if let Some(shared) = SHARED.lock().unwrap().as_ref() {
                    shared
                        .lock()
                        .unwrap()
                        .input
                        .push(Input::KeyUp(wparam.0 as u32));
                }
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                if let Some(shared) = SHARED.lock().unwrap().as_ref() {
                    let s = shared.lock().unwrap();
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    if !s.rgba.is_empty() {
                        // Nearest-neighbour stretch: sharp at any scale (no
                        // GDI smoothing blur); 1:1 is pixel-exact anyway.
                        let _ = SetStretchBltMode(hdc, COLORONCOLOR);
                        let bmi = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: GLASS_W as i32,
                                biHeight: -(GLASS_H as i32), // top-down
                                biPlanes: 1,
                                biBitCount: 32,
                                biCompression: BI_RGB.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        StretchDIBits(
                            hdc,
                            0,
                            0,
                            rc.right - rc.left,
                            rc.bottom - rc.top,
                            0,
                            0,
                            GLASS_W as i32,
                            GLASS_H as i32,
                            Some(s.rgba.as_ptr().cast()),
                            &bmi,
                            DIB_RGB_COLORS,
                            SRCCOPY,
                        );
                    }
                    // The frame-rate line: drawn by GDI on top of the blit so
                    // it stays readable at any window scale.
                    if !s.hud.is_empty() && s.hud_font != 0 {
                        let font = HFONT(s.hud_font as *mut core::ffi::c_void);
                        let old = SelectObject(hdc, HGDIOBJ(font.0));
                        let _ = SetBkMode(hdc, OPAQUE);
                        let _ = SetBkColor(hdc, COLORREF(0x0010_1010));
                        let _ = SetTextColor(hdc, COLORREF(0x00ff_ffff));
                        let wide: Vec<u16> = s.hud.encode_utf16().collect();
                        let _ = TextOutW(hdc, 8, 8, &wide);
                        let _ = SelectObject(hdc, old);
                    }
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub struct Window {
        pub hwnd: HWND,
        pub scale: f32,
    }

    impl Window {
        /// A DPI-aware window whose CLIENT area is exactly `scale * glass`
        /// (physical pixels): the phone aspect 690:1206 holds whatever the
        /// monitor scale factor is. `scale` 0 = fit the primary screen.
        pub fn new(scale: f32) -> Result<Self, String> {
            unsafe {
                // Without this Windows bitmap-scales the whole window by the
                // monitor scale factor: the blur the first build had.
                let _ = SetProcessDpiAwarenessContext(
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                );
                // 0 = fit the primary screen; otherwise clamp the requested
                // zoom. Round to 0.01 steps (NOT /100-round: that sent an
                // explicit 0.75 to zero and the window collapsed to its
                // title bar).
                let scale = if scale > 0.0 {
                    scale.clamp(0.2, 2.0)
                } else {
                    // Fit the screen height (minus taskbar/title bar margins).
                    let sh = GetSystemMetrics(SM_CYSCREEN) as f32;
                    ((sh - 140.0) / GLASS_H).clamp(0.25, 1.0).mul_add(100.0, 0.0).round() / 100.0
                };
                let hinstance = GetModuleHandleW(None)
                    .map_err(|e| format!("GetModuleHandleW: {e}"))?
                    .into();
                let class = w!("ShrikePreview");
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wndproc),
                    hInstance: hinstance,
                    lpszClassName: class,
                    style: CS_HREDRAW | CS_VREDRAW,
                    ..Default::default()
                };
                if RegisterClassExW(&wc) == 0 {
                    return Err("RegisterClassExW failed".into());
                }
                // Client area exactly scale * glass: AdjustWindowRectEx grows
                // the rect by the title bar / borders.
                let style = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0);
                let mut rc = windows::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: (GLASS_W * scale) as i32,
                    bottom: (GLASS_H * scale) as i32,
                };
                let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE::default());
                let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    w!("Shrike Preview - Core runtime, production raster"),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    w,
                    h,
                    None,
                    None,
                    Some(hinstance),
                    None,
                )
                .map_err(|e| {
                    let last = windows::Win32::Foundation::GetLastError();
                    format!("CreateWindowExW: {e} (GetLastError {last:?})")
                })?;
                let _ = ShowWindow(hwnd, SW_SHOW);
                let mut rc = windows::Win32::Foundation::RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                println!(
                    "window client: {}x{} (scale {scale:.2}, glass aspect {:#.3})",
                    rc.right - rc.left,
                    rc.bottom - rc.top,
                    GLASS_W / GLASS_H
                );
                Ok(Self { hwnd, scale })
            }
        }

        pub fn pump(&self) -> bool {
            // True while the loop should keep running.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return false;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            true
        }

        pub fn invalidate(&self) {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        pub fn wait(&self, ms: u32) {
            unsafe {
                windows::Win32::System::Threading::Sleep(ms);
            }
        }
    }
}

/// Interactive window: the same tick → rasterize → blit loop the game runs,
/// driven by wall-clock dt.
#[cfg(windows)]
fn windowed(engine: &mut Engine<PreviewHost>, args: &Args) {
    use win::*;

    println!(
        "shrike preview: click = tap / tile, 1-9 = app, Esc = back, arrows/Enter = app keys\n\
         (windowed mode; use --dump N for headless frames)"
    );
    let window = match Window::new(args.scale) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("window: {e}");
            std::process::exit(1);
        }
    };
    // The HUD font (the frame-rate line) and the 1 ms timer the frame pacing
    // needs: the default 15.6 ms tick made every Sleep overshoot.
    unsafe {
        let _ = timeBeginPeriod(1);
    }
    let hud_font = create_hud_font();
    let shared = Arc::new(Mutex::new(Shared {
        rgba: Vec::new(),
        scale: window.scale,
        input: Vec::new(),
        hud: String::new(),
        hud_font: hud_font.0 as usize,
    }));
    *SHARED.lock().unwrap() = Some(shared.clone());

    let mut buf = Vec::new();
    let mut last = Instant::now();
    // One second of frames: the real loop rate and where the frame time went.
    let mut stats_at = Instant::now();
    let mut frames: u32 = 0;
    let mut tick_ms = 0.0f64;
    let mut raster_ms = 0.0f64;
    // 60 fps: the frame deadline (the game's tick rate).
    const FRAME_US: u64 = 16_667;
    // Keys held down right now (Win32 VK codes): an app's SRK module reads
    // them through its `input` permission (Doom's movement and run keys are
    // held, not tapped).
    let mut held: Vec<u32> = Vec::new();
    loop {
        let frame_start = Instant::now();
        if !window.pump() {
            break;
        }
        // Input this frame.
        let input: Vec<Input> = {
            let mut s = shared.lock().unwrap();
            std::mem::take(&mut s.input)
        };
        let mut quit = false;
        for ev in input {
            match ev {
                Input::Tap(gx, gy) => {
                    if engine.phone_active().is_some() {
                        engine.phone_tap(1);
                    } else if let Some(name) = home_tile_at(&engine.host().tile_labels(), gx, gy) {
                        engine.host_mut().tap_tile(&name);
                    }
                }
                Input::Key(vk) => match vk {
                    K_ESC => {
                        if engine.phone_active().is_some() {
                            engine.phone_close_app();
                        } else {
                            quit = true;
                        }
                    }
                    // With an app screen up every key belongs to the app
                    // (digits are Doom's weapon keys, not tile shortcuts).
                    v @ (0x31..=0x39) if engine.phone_active().is_none() => {
                        let i = (v - 0x31) as usize;
                        let tiles = engine.host().tile_labels();
                        if let Some((name, _)) = tiles.get(i) {
                            engine.host_mut().tap_tile(name);
                        }
                    }
                    v => {
                        if !held.contains(&v) {
                            held.push(v);
                        }
                        engine.phone_raw_keys(&[v]);
                    }
                },
                Input::KeyUp(vk) => held.retain(|k| *k != vk),
            }
        }
        if quit {
            break;
        }
        engine.phone_held_keys(&held);

        let now = Instant::now();
        let dt = (now - last).as_secs_f64().clamp(0.001, 0.05);
        last = now;
        engine.tick(dt);
        drain_events(engine, args.quiet);
        let tick_done = Instant::now();
        let rgba = render_frame(engine, &mut buf);
        {
            let mut s = shared.lock().unwrap();
            s.rgba = rgba;
            // GDI's 32bpp BI_RGB DIBs are BGRA; the rasterizer produces RGBA
            // (the accent colour came out orange before this swap).
            for px in s.rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        let raster_done = Instant::now();
        tick_ms += (tick_done - now).as_secs_f64() * 1000.0;
        raster_ms += (raster_done - tick_done).as_secs_f64() * 1000.0;
        frames += 1;
        window.invalidate();
        // Once a second: the loop rate, the frame time and its two halves,
        // in the window title, over the frame and (unless --quiet) on stdout.
        let window_s = stats_at.elapsed().as_secs_f64();
        if window_s >= 1.0 {
            let n = frames as f64;
            let line = format!(
                "{:.1} fps  {:.1} ms/frame  tick {:.1}  raster {:.1}",
                n / window_s,
                window_s * 1000.0 / n,
                tick_ms / n,
                raster_ms / n
            );
            set_title(window.hwnd, &format!("Shrike Preview — {line}"));
            shared.lock().unwrap().hud = line.clone();
            if !args.quiet {
                println!("[fps] {line}");
            }
            stats_at = Instant::now();
            frames = 0;
            tick_ms = 0.0;
            raster_ms = 0.0;
        }
        // Pace to the 60 fps deadline (the 1 ms timer makes the sleep land
        // within a millisecond of it).
        let spent = frame_start.elapsed();
        let target = std::time::Duration::from_micros(FRAME_US);
        if spent < target {
            let ms = ((target - spent).as_micros() + 500) / 1000;
            window.wait(ms as u32);
        }
    }
    unsafe {
        let _ = timeEndPeriod(1);
    }
}

#[cfg(not(windows))]
fn windowed(_engine: &mut Engine<PreviewHost>, _args: &Args) {
    eprintln!("windowed preview needs Windows; use --dump");
    std::process::exit(1);
}
