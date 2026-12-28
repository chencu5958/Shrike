//! Native Game UI bridge (`vise_gameui_api_v1`), obtained from `vise_core.dll`.
//!
//! Core uses it for the things only the game's own UI can do: registering the
//! phone tile (`phone_app_add`), generating its icon (`picture_rgba`) and
//! polling taps (`phone_app_poll`). Everything else (drawing) goes through the
//! overlay HUD callback in `bridge::vise::hud`.
//!
//! The table layout comes from [`super::abi::ViseGameuiApiV1`], which
//! is generated from `core/include/vise/game_ui.hpp` by `tools/vise-sync`.
//! `vise_core_get_gameui_api` copies the host's table into a zeroed struct, so
//! slots the host did not fill (an older host, a smaller table) read as `None`
//! and are never called.

use super::abi::{
    ViseGameuiApiV1, ViseGameuiAtlas, ViseGameuiAtlasFont, ViseGameuiAtlasRect, ViseGameuiGlyph,
    ViseGameuiPhoneAppV1, ViseGameuiPhoneGridV1, ViseGameuiPhoneStateV1,
};
use std::ffi::{c_char, c_void, CStr, CString};

/// Smallest table this module can use: through `picture_rgba` (the last slot
/// it calls).
pub const GAMEUI_MIN_SIZE: usize =
    std::mem::offset_of!(ViseGameuiApiV1, picture_rgba) + std::mem::size_of::<usize>();

/// Smallest table that also carries `game_atlas` (the slot after
/// `picture_source`).
pub const GAMEUI_ATLAS_SIZE: usize =
    std::mem::offset_of!(ViseGameuiApiV1, game_atlas) + std::mem::size_of::<usize>();

/// Slots VISE appended after `glyph_atlas` in ABI 1.11 (commit fa5e3fc): the
/// fourteen settings-page entries, `raster_frame`, then `sprite_budget`.
/// The generated table ([`ViseGameuiApiV1`], from the bundled VISE headers)
/// stops at `glyph_atlas`, so the two tail pointers are read from an
/// over-sized copy of the table (`vise_core_get_gameui_api` copies
/// `min(buffer, host table)` bytes and writes the filled size to `size`).
const TAIL_SETTINGS_PAGE_SLOTS: usize = 14;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GameUiTail {
    settings_page: [usize; TAIL_SETTINGS_PAGE_SLOTS],
    raster_frame: usize,
    sprite_budget: usize,
}

/// Smallest host table that carries `sprite_budget`.
pub const GAMEUI_SPRITE_BUDGET_SIZE: usize =
    std::mem::size_of::<ViseGameuiApiV1>() + std::mem::size_of::<GameUiTail>();

/// `vise_gameui_sprite_budget_v1`: how many script sprites (`_DRAW_SCRIPT_SPRITE_WITH_UV`)
/// went through VISE's native registry this game frame, against the game's
/// 400-sprite list (`warn_at` 360). `other` counts the other two sprite calls.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteBudget {
    pub size: u32,
    pub frame: u32,
    pub current: u32,
    pub peak: u32,
    pub cap: u32,
    pub warn_at: u32,
    pub other: u32,
}

type SpriteBudgetFn = unsafe extern "C" fn(*mut c_void, *mut SpriteBudget) -> i32;

/// A copy of the host's Game UI table.
pub struct GameUi {
    table: Box<ViseGameuiApiV1>,
    ctx: *mut c_void,
    /// `sprite_budget`, when the host's table is long enough to have it.
    sprite_budget: Option<SpriteBudgetFn>,
}

// The table is a read-only copy owned by this struct; the host keeps its own
// state behind `ctx`. The slots used here are thread-safe on the host side
// (`phone_is_open` / `phone_screen_rect` are documented as safe from both the
// script and the render/UI threads).
unsafe impl Send for GameUi {}
unsafe impl Sync for GameUi {}

impl GameUi {
    /// Ask `vise_core.dll` for its Game UI table. Returns `None` when the core
    /// is not loaded, the table is not published yet, or it is too small for
    /// the slots used here.
    #[cfg(windows)]
    pub fn acquire() -> Option<Self> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        type GetGameUiFn = unsafe extern "C" fn(*mut c_void, u32) -> i32;

        let dll: Vec<u16> = "vise_core.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(dll.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let proc = unsafe { GetProcAddress(module, c"vise_core_get_gameui_api".as_ptr()) };
        if proc.is_null() {
            return None;
        }
        let get: GetGameUiFn = unsafe { std::mem::transmute(proc) };

        let base = std::mem::size_of::<ViseGameuiApiV1>();
        // An over-sized buffer, so the slots VISE appended after the generated
        // table (`raster_frame`, `sprite_budget`) come back too.
        let mut buf = vec![0u8; GAMEUI_SPRITE_BUDGET_SIZE];
        let ok = unsafe { get(buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
        if ok == 0 {
            return None;
        }
        let mut api = Box::new(ViseGameuiApiV1::default());
        unsafe {
            std::ptr::copy_nonoverlapping(buf.as_ptr(), api.as_mut() as *mut _ as *mut u8, base);
        }
        if api.available == 0 || (api.size as usize) < GAMEUI_MIN_SIZE {
            return None;
        }
        let tail: GameUiTail =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(base) as *const GameUiTail) };
        let sprite_budget = if (api.size as usize) >= GAMEUI_SPRITE_BUDGET_SIZE && tail.sprite_budget != 0 {
            Some(unsafe { std::mem::transmute::<usize, SpriteBudgetFn>(tail.sprite_budget) })
        } else {
            None
        };
        let ctx = api.ctx;
        Some(Self { table: api, ctx, sprite_budget })
    }

    #[cfg(not(windows))]
    pub fn acquire() -> Option<Self> {
        None
    }

    /// Upload an RGBA8 icon and return its picture key.
    pub fn picture_rgba(&self, name: &str, width: u32, height: u32, pixels: &[u8]) -> Option<u64> {
        let f = self.table.picture_rgba?;
        let cname = CString::new(name).ok()?;
        let mut key: u64 = 0;
        let status = unsafe {
            f(
                self.ctx,
                cname.as_ptr(),
                width,
                height,
                pixels.as_ptr(),
                pixels.len(),
                &mut key,
            )
        };
        if status == 0 && key != 0 {
            Some(key)
        } else {
            None
        }
    }

    /// Register a phone home tile; returns its app id.
    pub fn phone_app_add(&self, name: &str, label: &str, icon_key: u64) -> Option<u32> {
        let f = self.table.phone_app_add?;
        let cname = CString::new(name).ok()?;
        let clabel = CString::new(label).ok()?;
        let mut id: u32 = 0;
        let _status = unsafe { f(self.ctx, cname.as_ptr(), clabel.as_ptr(), icon_key, &mut id) };
        // When the phone home is closed the call returns VISE_ERR_UNAVAILABLE
        // with the queued id in `id`; the tile lands on the next grid fill.
        if id != 0 { Some(id) } else { None }
    }

    /// Poll a tile: `Some(n)` when it was opened `n` times since the last poll.
    pub fn phone_app_poll(&self, id: u32) -> Option<u32> {
        let f = self.table.phone_app_poll?;
        let mut opened: u32 = 0;
        let status = unsafe { f(self.ctx, id, &mut opened) };
        if status == 0 {
            Some(opened)
        } else {
            None
        }
    }

    /// VISE's own script-sprite counter for this game frame (ABI 1.11).
    /// `None` on an older host (the slot is past the end of its table).
    pub fn sprite_budget(&self) -> Option<SpriteBudget> {
        let f = self.sprite_budget?;
        let mut out = SpriteBudget {
            size: std::mem::size_of::<SpriteBudget>() as u32,
            ..Default::default()
        };
        let status = unsafe { f(self.ctx, &mut out) };
        if status == 0 && out.cap != 0 { Some(out) } else { None }
    }

    /// True when the host's table carries the slot `field` (the table is
    /// append-only: a smaller host table reads as `None`).
    fn has(&self, size: usize) -> bool {
        (self.table.size as usize) >= size
    }

    /// `phone_screen_state`: the phone home's lifecycle, grid generations and
    /// the current focus owner. Safe on the script thread.
    pub fn phone_screen_state(&self) -> Option<ViseGameuiPhoneStateV1> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_screen_state) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_screen_state?;
        let mut st = ViseGameuiPhoneStateV1 {
            size: std::mem::size_of::<ViseGameuiPhoneStateV1>() as u32,
            ..Default::default()
        };
        (unsafe { f(self.ctx, &mut st) } == 0).then_some(st)
    }

    /// `phone_selected_app`: the focused app of our own (NOT_FOUND without a
    /// focus event on a custom app).
    pub fn phone_selected_app(&self) -> Option<ViseGameuiPhoneAppV1> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_selected_app) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_selected_app?;
        let mut app = ViseGameuiPhoneAppV1::default();
        (unsafe { f(self.ctx, &mut app) } == 0).then_some(app)
    }

    /// `phone_grid_snapshot`: the live home grid (tiles with their app ids).
    pub fn phone_grid_snapshot(&self) -> Option<ViseGameuiPhoneGridV1> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_grid_snapshot) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_grid_snapshot?;
        let mut grid = ViseGameuiPhoneGridV1 {
            size: std::mem::size_of::<ViseGameuiPhoneGridV1>() as u32,
            ..Default::default()
        };
        (unsafe { f(self.ctx, &mut grid) } == 0).then_some(grid)
    }

    /// `phone_overlay_set`: claim (`active`) or release overlay ownership of
    /// the phone home screen under `token` (the app's tile id; 0 = any).
    /// Returns the VISE status, or `None` when the host has no such slot.
    pub fn phone_overlay_set(&self, token: u32, active: bool, label: &str) -> Option<i32> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_overlay_set) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_overlay_set?;
        let label = CString::new(label).ok()?;
        Some(unsafe { f(self.ctx, token, if active { 1 } else { 0 }, label.as_ptr()) })
    }

    /// `phone_select_watch`: take the phone's Select events whose parameter is
    /// `hash` from the phone script (the game then does nothing with them) and
    /// count the presses. Hold it only while a screen of ours is up.
    pub fn phone_select_watch(&self, hash: u32, on: bool) -> Option<i32> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_select_watch) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_select_watch?;
        Some(unsafe { f(self.ctx, hash, if on { 1 } else { 0 }) })
    }

    /// `phone_select_poll`: presses of the watched `hash` since the last poll.
    pub fn phone_select_poll(&self, hash: u32) -> Option<u32> {
        const SIZE: usize =
            std::mem::offset_of!(ViseGameuiApiV1, phone_select_poll) + std::mem::size_of::<usize>();
        if !self.has(SIZE) {
            return None;
        }
        let f = self.table.phone_select_poll?;
        let mut count: u32 = 0;
        (unsafe { f(self.ctx, hash, &mut count) } == 0).then_some(count)
    }

    /// `phone_is_open`: is the game's phone home registered (phone open)?
    /// `None` when the host table has no such slot.
    pub fn phone_is_open(&self) -> Option<bool> {
        let f = self.table.phone_is_open?;
        let mut open: i32 = 0;
        let status = unsafe { f(self.ctx, &mut open) };
        (status == 0).then_some(open != 0)
    }

    /// `phone_screen_rect`: the calibrated normalized (0..1) phone screen
    /// rectangle `[x, y, w, h]`. `None` when the slot is missing or the host
    /// answers with a degenerate rect.
    pub fn phone_screen_rect(&self) -> Option<[f32; 4]> {
        let f = self.table.phone_screen_rect?;
        let (mut x, mut y, mut w, mut h) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let status = unsafe { f(self.ctx, &mut x, &mut y, &mut w, &mut h) };
        (status == 0 && w > 0.0 && h > 0.0).then_some([x, y, w, h])
    }

    /// `phone_set_screen_rect`: recalibrate the normalized phone screen rect
    /// (ultrawide or custom aspect ratios). True when the host accepted it.
    pub fn phone_set_screen_rect(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        match self.table.phone_set_screen_rect {
            Some(f) => unsafe { f(self.ctx, x, y, w, h) == 0 },
            None => false,
        }
    }
}

/// One glyph of the kit atlas, copied out of the host's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasGlyph {
    pub code: u32,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub xoff: i16,
    pub advance: i16,
}

/// One face of the kit atlas (`plain`, `bold`, `condensed`, `heavy`), at the
/// pixel size it was rasterised at.
#[derive(Clone, Debug)]
pub struct AtlasFont {
    pub face: String,
    pub size: u32,
    pub line: i32,
    pub ascent: i32,
    pub descent: i32,
    pub pad: i32,
    pub cap_top: i32,
    pub cap: i32,
    /// Sorted by code (the host binary-searches its table).
    pub glyphs: Vec<AtlasGlyph>,
}

/// A named rectangle in the atlas, in atlas pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// A parsed copy of the host's UI kit atlas (`game_atlas`): the game's own
/// font glyphs and the kit's shapes, packed into one picture. `key` and
/// `texture_hash` are what `GRAPHICS::_DRAW_SCRIPT_SPRITE_WITH_UV` takes to
/// draw a piece of it as a script sprite.
#[derive(Clone, Debug)]
pub struct GameAtlas {
    pub key: u64,
    pub texture_hash: u32,
    pub width: u32,
    pub height: u32,
    pub fonts: Vec<AtlasFont>,
    pub shapes: Vec<(String, AtlasRect)>,
    pub icons: Vec<(String, AtlasRect)>,
}

/// Answer of one `game_atlas()` poll.
pub enum AtlasPoll {
    /// The atlas is built and parsed.
    Ready(Box<GameAtlas>),
    /// VISE is still drawing it on its worker thread; ask again later.
    Building,
    /// The host table has no such slot, or the build failed.
    Unsupported(String),
    /// The host answered with an error.
    Failed(String),
}

/// Copy a NUL-terminated host string.
unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Copy a `(name, rect)` table.
unsafe fn rects(p: *const ViseGameuiAtlasRect, count: u32) -> Vec<(String, AtlasRect)> {
    if p.is_null() || count == 0 {
        return Vec::new();
    }
    let list = unsafe { std::slice::from_raw_parts(p, count as usize) };
    list.iter()
        .map(|r| {
            (
                unsafe { cstr(r.name) },
                AtlasRect {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                },
            )
        })
        .collect()
}

/// Copy a glyph table.
unsafe fn glyphs(p: *const ViseGameuiGlyph, count: u32) -> Vec<AtlasGlyph> {
    if p.is_null() || count == 0 {
        return Vec::new();
    }
    let list = unsafe { std::slice::from_raw_parts(p, count as usize) };
    list.iter()
        .map(|g| AtlasGlyph {
            code: g.code,
            x: g.x,
            y: g.y,
            w: g.w,
            h: g.h,
            xoff: g.xoff,
            advance: g.advance,
        })
        .collect()
}

impl GameUi {
    /// `game_atlas`: VISE builds the UI kit atlas (the game's font glyphs and
    /// the kit's shapes) once a session. Call from the script tick thread.
    pub fn game_atlas(&self) -> AtlasPoll {
        let Some(f) = self.table.game_atlas else {
            return AtlasPoll::Unsupported("the host has no game_atlas slot".to_string());
        };
        if (self.table.size as usize) < GAMEUI_ATLAS_SIZE {
            return AtlasPoll::Unsupported("the host table is too small for game_atlas".to_string());
        }
        let mut out: *const ViseGameuiAtlas = std::ptr::null();
        let mut reason: *const c_char = std::ptr::null();
        let status = unsafe { f(self.ctx, &mut out, &mut reason) };
        let why = unsafe { cstr(reason) };
        if status != 0 {
            return AtlasPoll::Failed(if why.is_empty() {
                format!("game_atlas status {status}")
            } else {
                why
            });
        }
        if out.is_null() {
            return AtlasPoll::Building;
        }
        let a = unsafe { &*out };
        let mut fonts = Vec::new();
        if !a.fonts.is_null() && a.font_count > 0 {
            for font in unsafe { std::slice::from_raw_parts(a.fonts, a.font_count as usize) } {
                let f: &ViseGameuiAtlasFont = font;
                fonts.push(AtlasFont {
                    face: unsafe { cstr(f.face) },
                    size: f.size,
                    line: f.line,
                    ascent: f.ascent,
                    descent: f.descent,
                    pad: f.pad,
                    cap_top: f.cap_top,
                    cap: f.cap,
                    glyphs: unsafe { glyphs(f.glyphs, f.glyph_count) },
                });
            }
        }
        AtlasPoll::Ready(Box::new(GameAtlas {
            key: a.key,
            texture_hash: a.texture_hash,
            width: a.width,
            height: a.height,
            fonts,
            shapes: unsafe { rects(a.shapes, a.shape_count) },
            icons: unsafe { rects(a.icons, a.icon_count) },
        }))
    }
}

/// A 64x64 tile icon: dark square, amber frame, light centre block.
pub fn generated_icon() -> Vec<u8> {
    const SIZE: u32 = 64;
    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let o = ((y * SIZE + x) * 4) as usize;
            let edge = x < 3 || y < 3 || x >= SIZE - 3 || y >= SIZE - 3;
            let centre = (20..44).contains(&x) && (20..44).contains(&y);
            let (r, g, b) = if edge {
                (242u8, 140u8, 38u8)
            } else if centre {
                (217u8, 230u8, 255u8)
            } else {
                (26u8, 33u8, 51u8)
            };
            px[o] = r;
            px[o + 1] = g;
            px[o + 2] = b;
            px[o + 3] = 255;
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_64x64_rgba() {
        let icon = generated_icon();
        assert_eq!(icon.len(), 64 * 64 * 4);
        // Corner pixel is the amber frame, centre is the light block.
        assert_eq!(&icon[0..4], &[242, 140, 38, 255]);
        let centre = ((32 * 64 + 32) * 4) as usize;
        assert_eq!(&icon[centre..centre + 4], &[217, 230, 255, 255]);
    }

    #[test]
    fn field_offsets_match_the_abi_order() {
        // 24-byte header (size, version, available, reserved, ctx) followed
        // by 8-byte function slots.
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, phone_app_add), 144);
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, phone_app_poll), 384);
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, picture_rgba), 592);
        assert_eq!(GAMEUI_MIN_SIZE, 592 + 8);
    }

    #[test]
    fn sprite_budget_sits_after_the_generated_table() {
        // VISE ABI 1.11 appends the 14 settings-page slots, `raster_frame`
        // and `sprite_budget` after `glyph_atlas` (the last slot our
        // generated table has).
        let base = std::mem::size_of::<ViseGameuiApiV1>();
        assert_eq!(base, std::mem::offset_of!(ViseGameuiApiV1, glyph_atlas) + 8);
        assert_eq!(GAMEUI_SPRITE_BUDGET_SIZE, base + 16 * 8);
        // `vise_gameui_sprite_budget_v1` is seven u32s.
        assert_eq!(std::mem::size_of::<SpriteBudget>(), 28);
        assert_eq!(std::mem::offset_of!(SpriteBudget, warn_at), 20);
        assert_eq!(std::mem::offset_of!(SpriteBudget, other), 24);
    }
}
