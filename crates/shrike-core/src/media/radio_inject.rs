//! Radio injection: let the game's own radio play a Shrike Music track.
//!
//! Same mechanism as the Spotify-radio mod (the PS5 VI-Patch method, VISE
//! 1.0.2.1): the wave player's `GenerateFrame` is slot 0 of its vtable
//! (`image + 0x65F4E20` -> `image + 0x34EB0`). Each mixer tick it decodes 256
//! frames per channel into the mixer's channel buffers
//! (`[[image + 0xA923120] + 0x28] + slot * 0x400`, 256 f32 per slot; slots
//! are the u16s at wave player `+0x08`, channel count at `+0x78`). We replace
//! that slot with [`generate_hook`]: the game's function runs first, then for
//! wave players of the custom station(s) in the radio list (name hash in the
//! custom text-hook range `0x4C415251..=0x4C415350`, sound id at station
//! `+0x08` matching wave player `+0x34`) we overwrite the buffer with the
//! frames our audio thread pushed into the ring ([`push_frame`]) or silence.
//!
//! The game plays a wave at `-headroom` (`wp + 0xEC`, f32 dB), so each block
//! is raised by that headroom: our decoded stream is already loudness-matched
//! to -14 LUFS (see `audio.rs`), the level the game's own radio masters at,
//! so it plays as loud as the station it sits on. With nothing queued the
//! station gets silence, never another stream's audio.
//!
//! Only audio output changes: the wave player buffers. The radio state and
//! the station list are read-only here (the game image is located like the
//! tuner module does: the Xbox build runs in a PC runtime, so the executable
//! is the runtime, not the game image module; the radio object's vtable is
//! the strong check).
//!
//! Mechanism and the station-clone recipe are ported from c4k3ss's
//! GTA-VI-Spotify-Radio (`asi/src/inject.rs`, `asi/src/setup.rs`, MIT
//! License, see `NOTICE`).

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The sample rate the ring and the game mixer tick run at.
pub const SR: u32 = 48000;
/// Frames per mixer tick (256 / 48000 s = 187.5 ticks/s).
const FRAMES: usize = 256;
/// Ring capacity in frames (1.37 s), stereo interleaved.
const NFR: usize = 1 << 16;
/// Start (again) once 60 ms are queued.
const PREROLL: u32 = 2880;
/// More than 300 ms queued: drop back to [`PREROLL`] (only after a stall).
const HIGH: u32 = 14400;

/// `image + 0x0AB5CDF8` holds a qword pointer to the radio object `R`.
const RADIO_OBJECT_RVA: usize = 0x0AB5_CDF8;
/// `R`'s vtable (`image + 0x061DA110`).
const RADIO_VTABLE_RVA: usize = 0x061D_A110;
const O_LIST: usize = 0x40;
const O_COUNT: usize = 0x840;
const ST_ASSET: usize = 0x360;
const ST_NAME: usize = 0x08;
/// The station's sound id (u16; `0xffff` until the game gives it one).
const ST_SOUND: usize = 0x08;
/// The stock music station the carrier is cloned from (VCRR).
const TEMPLATE_HASH: u32 = 0xA7E5_57A1;
/// Station layout (same build the tuner module reads: 1.0.2.1).
const O_WHEEL: usize = 0x964;
const O_CUR: usize = 0xF60;
/// `0x140643DB0(radio, 0)` -> the player's radio emitter: the ped radio
/// entity when one is active (headset/earbuds), else the vehicle's.
const FN_PLAYER_EMITTER: usize = 0x643DB0;
const EM_STATION: usize = 0x1C0;
const ST_SIZE: usize = 0x670;
const AS_OFF: usize = 0x700;
const AS_MAX: usize = 0x400;
const ST_SLOT: usize = 0x61C;
/// The custom stations' name-hash range (VISE's text-hook pool).
const CUSTOM_STATION_FIRST: u32 = 0x4C41_5251;
const CUSTOM_STATION_LAST: u32 = 0x4C41_5350;

/// The wave player vtable and its slot 0 (`GenerateFrame`).
const VT_WAVE_PLAYER_RVA: usize = 0x065F_4E20;
const FN_GENERATE_RVA: usize = 0x0003_4EB0;
/// `[image + G_OUT] + 0x28` = the mixer's channel buffers.
const G_OUT_RVA: usize = 0x0A92_3120;
const OUT_BUFS: usize = 0x28;
/// `[image + G_AUDIO] + 0x1548` = the mixer tick counter.
const G_AUDIO_RVA: usize = 0x0A92_4088;
const AUDIO_TICK: usize = 0x1548;
const WP_SLOTS: usize = 0x08;
const WP_SOUND_ID: usize = 0x34;
const WP_CHANNELS: usize = 0x78;
/// Wave player `+0xEC` (f32): the wave's headroom in dB (the game plays it at
/// `-headroom`).
const WP_HEADROOM: usize = 0xEC;
const HEADROOM_MAX: f32 = 24.0;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static IMAGE: AtomicUsize = AtomicUsize::new(0);
static SLOT: AtomicUsize = AtomicUsize::new(0);
/// The audio track that owns the ring (0 = none): its decoded frames are fed
/// into the game radio.
static OWNER: AtomicU64 = AtomicU64::new(0);
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
/// Installed-once failure reason (when the hook cannot go in).
static ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Interleaved stereo f32 bits. Relaxed atomics (plain moves on x86): if the
/// producer ever laps a stalled reader, that block is torn audio, never a
/// data race.
static RING: [AtomicU32; NFR * 2] = [const { AtomicU32::new(0) }; NFR * 2];
/// Frames written (producer) / played (hook).
static W: AtomicU32 = AtomicU32::new(0);
static R: AtomicU32 = AtomicU32::new(0);
static PRIMED: AtomicBool = AtomicBool::new(false);

/// The sound ids of the custom stations in the radio list (refreshed on the
/// script tick, read by the hook).
static CUSTOM_IDS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static CUSTOM_COUNT: AtomicU32 = AtomicU32::new(0);
/// Our carrier station (a cloned stock music station, in a page of ours).
static CLONE: AtomicUsize = AtomicUsize::new(0);
/// How many times the VISE station in the list was replaced by our carrier.
static SWAPS: AtomicU64 = AtomicU64::new(0);
/// Last stage `adopt_carrier` reached and its values (diagnostics).
static ADOPT: Mutex<String> = Mutex::new(String::new());

fn adopt_note(s: String) {
    *ADOPT.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

/// The injected track's title / artist (from the audio binding): what the
/// radio wheel's song and artist lines should read while our audio plays.
static NOW_TEXT: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
/// VISE text-hook keys for those words (0 = none); the two native hooks return them.
static SONG_KEY: AtomicU32 = AtomicU32::new(0);
static ARTIST_KEY: AtomicU32 = AtomicU32::new(0);
static TEXT_HOOKED: AtomicBool = AtomicBool::new(false);
/// Original first bytes of the two hooked natives (address, bytes).
static TEXT_ORIG: Mutex<[(usize, [u8; TEXT_HOOK_LEN]); 2]> =
    Mutex::new([(0, [0u8; TEXT_HOOK_LEN]); 2]);

/// `AUDIO::_FIND_ENTITY_RADIO_SONG_TEXT` / `_ARTIST_TEXT`: the text key of the
/// song / artist the game thinks the entity's radio plays (its carrier song).
const FN_SONG_TEXT_RVA: usize = 0x04BF_3A10;
const FN_ARTIST_TEXT_RVA: usize = 0x04BF_39B0;
/// `mov rax, imm64; ret` (12 bytes): both natives return an i32 text key.
const TEXT_HOOK_LEN: usize = 12;

unsafe extern "system" fn song_text_hook() -> i32 {
    SONG_KEY.load(Ordering::Relaxed) as i32
}

unsafe extern "system" fn artist_text_hook() -> i32 {
    ARTIST_KEY.load(Ordering::Relaxed) as i32
}

/// The words the wheel should show for the injected track (empty = stock).
pub fn set_now_playing_text(title: &str, artist: &str) {
    let mut t = NOW_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if t.0 != title || t.1 != artist {
        t.0 = title.to_string();
        t.1 = artist.to_string();
    }
}

/// The words last set by the audio binding.
pub fn now_playing_text() -> (String, String) {
    NOW_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The text keys the native hooks currently return (0 = stock).
pub fn now_playing_keys() -> (u32, u32) {
    (SONG_KEY.load(Ordering::Relaxed), ARTIST_KEY.load(Ordering::Relaxed))
}

#[cfg(windows)]
unsafe fn text_hook_apply(install: bool) -> bool {
    use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let Some(image) = image::base() else {
        return false;
    };
    let targets = [
        (FN_SONG_TEXT_RVA, song_text_hook as usize),
        (FN_ARTIST_TEXT_RVA, artist_text_hook as usize),
    ];
    let mut orig = TEXT_ORIG.lock().unwrap_or_else(|e| e.into_inner());
    let mut ok = true;
    for (i, (rva, hook)) in targets.iter().enumerate() {
        let at = image + rva;
        unsafe {
            let mut old = PAGE_PROTECTION_FLAGS(0);
            if VirtualProtect(at as *const _, TEXT_HOOK_LEN, PAGE_READWRITE, &mut old).is_err() {
                ok = false;
                continue;
            }
            if install {
                if orig[i].0 != at {
                    std::ptr::copy_nonoverlapping(at as *const u8, orig[i].1.as_mut_ptr(), TEXT_HOOK_LEN);
                    orig[i].0 = at;
                }
                let mut code = [0u8; TEXT_HOOK_LEN];
                code[0] = 0x48;
                code[1] = 0xB8;
                code[2..10].copy_from_slice(&(*hook as u64).to_le_bytes());
                code[10] = 0xC3;
                std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, TEXT_HOOK_LEN);
            } else if orig[i].0 == at {
                std::ptr::copy_nonoverlapping(orig[i].1.as_ptr(), at as *mut u8, TEXT_HOOK_LEN);
                orig[i].0 = 0;
            }
            let mut tmp = PAGE_PROTECTION_FLAGS(0);
            let _ = VirtualProtect(at as *const _, TEXT_HOOK_LEN, old, &mut tmp);
            let _ = FlushInstructionCache(GetCurrentProcess(), Some(at as *const _), TEXT_HOOK_LEN);
        }
    }
    if ok {
        TEXT_HOOKED.store(install, Ordering::Release);
    }
    ok
}

#[cfg(not(windows))]
unsafe fn text_hook_apply(_install: bool) -> bool {
    false
}

/// Text-hook keys for the track's words (0 clears them). Installs the two
/// native hooks while at least one key is set and puts the game's functions
/// back when none is.
pub fn set_now_playing_keys(song: u32, artist: u32) {
    SONG_KEY.store(song, Ordering::Relaxed);
    ARTIST_KEY.store(artist, Ordering::Relaxed);
    let want = song != 0 || artist != 0;
    if want != TEXT_HOOKED.load(Ordering::Acquire) {
        unsafe {
            text_hook_apply(want);
        }
    }
}

struct Blocks(UnsafeCell<[[f32; FRAMES * 3]; 2]>);
unsafe impl Sync for Blocks {}
static BLK: Blocks = Blocks(UnsafeCell::new([[0.0; FRAMES * 3]; 2]));
static SILENT: [f32; FRAMES * 3] = [0.0; FRAMES * 3];
static CLOCK: AtomicU32 = AtomicU32::new(u32::MAX);
static READY: AtomicU32 = AtomicU32::new(u32::MAX);
/// Per-tick registration of the station's wave players (up to two): the tick
/// builder's `close_tick` looks at the previous tick's players to find the
/// outgoing one of a song change.
static TICK_N: AtomicU32 = AtomicU32::new(0);
static TICK_AT: AtomicU32 = AtomicU32::new(u32::MAX);
static TICK_WP: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static TICK_H: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The wave player that must get silence this tick (the outgoing one of a
/// song change: the one that played alone the tick before).
static MUTE_WP: AtomicUsize = AtomicUsize::new(0);
/// The wave player of the last tick that had exactly one of ours.
static SOLO_WP: AtomicUsize = AtomicUsize::new(0);

pub static CALLS: AtomicU64 = AtomicU64::new(0);
pub static HITS: AtomicU64 = AtomicU64::new(0);
pub static BLOCKS: AtomicU64 = AtomicU64::new(0);
pub static UNDERRUNS: AtomicU64 = AtomicU64::new(0);
pub static MUTED: AtomicU64 = AtomicU64::new(0);
pub static OVERLAPS: AtomicU64 = AtomicU64::new(0);

/// A fresh owner token for one [`crate::audio::Audio`] track.
pub fn next_token() -> u64 {
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

#[inline]
unsafe fn rd(addr: usize) -> u32 {
    unsafe { std::ptr::read_unaligned(addr as *const u32) }
}

#[inline]
unsafe fn rq(addr: usize) -> usize {
    unsafe { std::ptr::read_unaligned(addr as *const usize) }
}

#[inline]
unsafe fn rw(addr: usize) -> u16 {
    unsafe { std::ptr::read_unaligned(addr as *const u16) }
}

#[inline]
unsafe fn wd(addr: usize, v: u32) {
    unsafe { std::ptr::write_unaligned(addr as *mut u32, v) }
}

#[inline]
unsafe fn wq(addr: usize, v: usize) {
    unsafe { std::ptr::write_unaligned(addr as *mut usize, v) }
}

/// The template asset's real length: everything up to the first
/// `0x10 ? 0xa0 0xaa 0xaa` marker after the 12-byte header (the bytes past it
/// are not part of the asset), or the whole block when there is no marker.
fn asset_len(a: &[u8]) -> usize {
    for k in 12..a.len().saturating_sub(5) {
        if a[k] == 0x10 && a[k + 2] == 0xa0 && a[k + 3] == 0xaa && a[k + 4] == 0xaa {
            return k;
        }
    }
    a.len()
}

#[inline]
fn plausible_ptr(p: usize) -> bool {
    // x64 user-mode canonical addresses: the game image and its heap sit low,
    // plugin DLLs (VISE's radio descriptor pool) load near the top (0x7fff...).
    p > 0x1_0000 && p < 0x0000_8000_0000_0000
}

#[cfg(windows)]
mod image {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W,
        TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;

    use super::{plausible_ptr, rd, rq, RADIO_OBJECT_RVA, RADIO_VTABLE_RVA};

    /// The image's PE header TimeDateStamp, or 0 when the header was
    /// stripped or rewritten (a runtime may edit it).
    const COFF_TIMESTAMP: u32 = 0x6AF7_83D4;
    static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

    unsafe fn pe_timestamp(base: usize) -> u32 {
        unsafe {
            if rd(base) & 0xFFFF != 0x5A4D {
                return 0;
            }
            let e = rd(base + 0x3C) as usize;
            if e == 0 || e > 0x1000 || rd(base + e) != 0x0000_4550 {
                return 0;
            }
            rd(base + e + 8)
        }
    }

    struct ModuleInfo {
        base: usize,
        size: u32,
        name: String,
        timestamp: u32,
    }

    fn loaded_modules() -> Vec<ModuleInfo> {
        let mut out = Vec::new();
        let Ok(snap) = (unsafe {
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, GetCurrentProcessId())
        }) else {
            return out;
        };
        let mut entry = MODULEENTRY32W {
            dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe {
            let mut ok = Module32FirstW(snap, &mut entry).is_ok();
            while ok {
                let n = entry
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szModule.len());
                let name = String::from_utf16_lossy(&entry.szModule[..n]);
                let base = entry.modBaseAddr as usize;
                out.push(ModuleInfo {
                    base,
                    size: entry.modBaseSize,
                    name,
                    timestamp: pe_timestamp(base),
                });
                ok = Module32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    fn holds_radio_object(base: usize, size: u32) -> bool {
        if (size as usize) <= RADIO_OBJECT_RVA + 8 {
            return false;
        }
        let radio = unsafe { rq(base + RADIO_OBJECT_RVA) };
        plausible_ptr(radio) && unsafe { rq(radio) } == base + RADIO_VTABLE_RVA
    }

    fn find_image() -> Option<usize> {
        let mods = loaded_modules();
        if let Some(m) = mods.iter().find(|m| holds_radio_object(m.base, m.size)) {
            return Some(m.base);
        }
        if let Some(m) = mods
            .iter()
            .filter(|m| m.size >= 0x0100_0000)
            .find(|m| m.name.to_ascii_lowercase().contains("-image-"))
        {
            return Some(m.base);
        }
        mods.iter().find(|m| m.timestamp == COFF_TIMESTAMP).map(|m| m.base)
    }

    /// The game image base (cached once found).
    pub fn base() -> Option<usize> {
        let cached = IMAGE_BASE.load(Ordering::Relaxed);
        if cached != 0 {
            return Some(cached);
        }
        let found = find_image()?;
        IMAGE_BASE.store(found, Ordering::Relaxed);
        Some(found)
    }
}

#[cfg(not(windows))]
mod image {
    pub fn base() -> Option<usize> {
        None
    }
}

/// True when `sid` is the sound id of a custom station in the radio list.
fn is_custom_sid(sid: u16) -> bool {
    let n = CUSTOM_COUNT.load(Ordering::Acquire) as usize;
    for i in 0..n.min(CUSTOM_IDS.len()) {
        if CUSTOM_IDS[i].load(Ordering::Relaxed) as u16 == sid {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn adopt_carrier() {
    use windows::Win32::System::Memory::{
        VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE,
    };
    let Some(image) = image::base() else {
        adopt_note("1 no image".to_string());
        return;
    };
    unsafe {
        let radio = rq(image + RADIO_OBJECT_RVA);
        if !plausible_ptr(radio) || rq(radio) != image + RADIO_VTABLE_RVA {
            adopt_note(format!(
                "2 radio={radio:#x} vt={:#x} want={:#x}",
                if plausible_ptr(radio) { rq(radio) } else { 0 },
                image.wrapping_add(RADIO_VTABLE_RVA)
            ));
            return;
        }
        let count = rd(radio + O_COUNT) as usize;
        let wheel = rd(radio + O_WHEEL) as usize;
        if !(100..=255).contains(&count) || !(20..=24).contains(&wheel) {
            adopt_note(format!("3 count={count} wheel={wheel}"));
            return;
        }
        let list = radio + O_LIST;
        // The station VISE published for us: its name hash is in the custom
        // range. It is built from a stock descriptor with no stream, so the
        // game never gives it a sound id and never creates a wave player.
        let mut slot = usize::MAX;
        let mut ours = 0usize;
        let mut hash = 0u32;
        for i in 0..count {
            let st = rq(list + 8 * i);
            if !plausible_ptr(st) {
                continue;
            }
            let asset = rq(st + ST_ASSET);
            if !plausible_ptr(asset) {
                continue;
            }
            let h = rd(asset + ST_NAME);
            if (CUSTOM_STATION_FIRST..=CUSTOM_STATION_LAST).contains(&h) {
                slot = i;
                ours = st;
                hash = h;
                break;
            }
        }
        if slot == usize::MAX {
            let mut info = String::new();
            let mut plausible = 0u32;
            let mut near = String::new();
            for i in 0..count {
                let st = rq(list + 8 * i);
                if !plausible_ptr(st) {
                    continue;
                }
                plausible += 1;
                let a = rq(st + ST_ASSET);
                if !plausible_ptr(a) {
                    continue;
                }
                let h = rd(a + ST_NAME);
                if (h & 0xFFFF_0000) == 0x4C41_0000 {
                    near.push_str(&format!(" [{i}]st={st:#x} a={a:#x} h={h:#08x}"));
                }
            }
            for i in [19usize, 20, 21] {
                if i < count {
                    let st = rq(list + 8 * i);
                    let a = if plausible_ptr(st) { rq(st + ST_ASSET) } else { 0 };
                    let h = if plausible_ptr(a) { rd(a + ST_NAME) } else { 0 };
                    info.push_str(&format!(" [{i}]st={st:#x} a={a:#x} h={h:#08x}"));
                }
            }
            adopt_note(format!(
                "4 no custom station in {count} entries (plausible={plausible} list={list:#x} radio={radio:#x});{info}; near:{near}"
            ));
            return;
        }
        let mut clone = CLONE.load(Ordering::Acquire);
        if clone == 0 {
            // The stock music station to copy (VCRR): its asset carries a real
            // stream, which is what makes the game create wave players.
            let mut tpl = 0usize;
            let mut tpl_seen = 0usize;
            for i in 0..count {
                let st = rq(list + 8 * i);
                if !plausible_ptr(st) {
                    continue;
                }
                let asset = rq(st + ST_ASSET);
                if plausible_ptr(asset) && rd(asset + ST_NAME) == TEMPLATE_HASH {
                    tpl = st;
                    tpl_seen = rq(st);
                    break;
                }
            }
            if tpl == 0 {
                adopt_note(format!("5 template not in {count} entries (slot={slot} hash={hash:#x})"));
                return;
            }
            let ok = rq(tpl + 0x18) == tpl + 0x20
                && rq(tpl + 0x190) == tpl + 0x198
                && rq(tpl + 0x268) == tpl + 0x270;
            if !ok {
                adopt_note(format!(
                    "6 tpl={tpl:#x} tpl0={tpl_seen:#x} tpl18={:#x} tpl190={:#x} tpl268={:#x}",
                    rq(tpl + 0x18),
                    rq(tpl + 0x190),
                    rq(tpl + 0x268)
                ));
                return;
            }
            let asset = rq(tpl + ST_ASSET);
            let page = VirtualAlloc(None, 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            if page == 0 {
                adopt_note("7 VirtualAlloc failed".to_string());
                return;
            }
            std::ptr::copy_nonoverlapping(tpl as *const u8, page as *mut u8, ST_SIZE);
            std::ptr::copy_nonoverlapping(asset as *const u8, (page + AS_OFF) as *mut u8, AS_MAX);
            let a = std::slice::from_raw_parts((page + AS_OFF) as *const u8, AS_MAX);
            let alen = asset_len(a);
            std::ptr::write_bytes((page + AS_OFF + alen) as *mut u8, 0, AS_MAX - alen);
            // self pointers and the asset pointer
            for (off, d) in [(0usize, 0usize), (0x18, 0x20), (0x190, 0x198), (0x268, 0x270)] {
                wq(page + off, page + d);
            }
            wq(page + ST_ASSET, page + AS_OFF);
            // no sound id yet: the game assigns one when the station first
            // plays, and the wave players then carry it at `+0x34`
            std::ptr::write_unaligned((page + ST_SOUND) as *mut u16, u16::MAX);
            // reset state: no streams, no physical slot
            wd(page + 0x14, 0);
            std::ptr::write_bytes((page + 0x20) as *mut u8, 0, 0x120 - 0x20);
            wq(page + 0x330, 0xffff_ffff);
            wd(page + 0x338, 0);
            wq(page + 0x340, 0x7f);
            wq(page + 0x348, 0x7f);
            std::ptr::write_bytes((page + 0x350) as *mut u8, 0, 0x10);
            std::ptr::write_bytes((page + 0x368) as *mut u8, 0, 0x3a0 - 0x368);
            wq(page + 0x3a0, 0xbff0_0000_0000_0000);
            std::ptr::write_bytes((page + 0x3e7) as *mut u8, 0, 0x60a - 0x3e7);
            wd(page + ST_SLOT, 0xffff_ffff);
            // asset: our name hash (the wheel row VISE made resolves it), no
            // tracks, no refs, no stereo submix effect
            wd(page + AS_OFF + 8, hash);
            if alen > 0x48 {
                wd(page + AS_OFF + 0x3c, 0);
                std::ptr::write_bytes((page + AS_OFF + 0x40) as *mut u8, 0, alen - 0x40);
            }
            wd(page + AS_OFF + 0x38, 0);
            wd(page + AS_OFF + 0x14, 0xffff_ffff);
            std::ptr::write_bytes((page + AS_OFF + 0x18) as *mut u8, 0, 0x28);
            wd(page + AS_OFF + 0x2c, 0xffff_ffff);
            clone = page;
            CLONE.store(clone, Ordering::Release);
        }
        if ours == clone {
            adopt_note(format!("9 carrier at slot {slot} clone={clone:#x}"));
            return;
        }
        // swap the list entry; anything already tuned to the old station (the
        // current station, the player's car radio emitter) follows
        wq(list + 8 * slot, clone);
        if rq(radio + O_CUR) == ours {
            wq(radio + O_CUR, clone);
        }
        let f: unsafe extern "system" fn(usize, u32) -> usize =
            std::mem::transmute(image + FN_PLAYER_EMITTER);
        let em = f(radio, 0);
        if plausible_ptr(em) && rq(em + EM_STATION) == ours {
            wq(em + EM_STATION, clone);
        }
        SWAPS.fetch_add(1, Ordering::Relaxed);
        adopt_note(format!("8 swapped slot={slot} clone={clone:#x}"));
    }
}

#[cfg(not(windows))]
fn adopt_carrier() {}

/// Re-reads the custom stations' sound ids from the radio list (script
/// thread, every tick: one pointer chase per station). The game gives a
/// station its sound id the first time it plays, so this keeps polling.
pub fn refresh_stations() {
    adopt_carrier();
    let Some(image) = image::base() else {
        publish_ids(&[]);
        return;
    };
    let mut ids = [0u16; 8];
    let mut n = 0usize;
    unsafe {
        let radio = rq(image + RADIO_OBJECT_RVA);
        if !plausible_ptr(radio) || rq(radio) != image + RADIO_VTABLE_RVA {
            publish_ids(&[]);
            return;
        }
        let count = rd(radio + O_COUNT);
        if !(100..=255).contains(&count) {
            publish_ids(&[]);
            return;
        }
        for i in 0..count as usize {
            let st = rq(radio + O_LIST + 8 * i);
            if !plausible_ptr(st) {
                continue;
            }
            let asset = rq(st + ST_ASSET);
            if !plausible_ptr(asset) {
                continue;
            }
            let hash = rd(asset + ST_NAME);
            if !(CUSTOM_STATION_FIRST..=CUSTOM_STATION_LAST).contains(&hash) {
                continue;
            }
            let sid = rw(st + ST_SOUND);
            if sid == 0 || sid == 0xffff {
                continue;
            }
            if n < ids.len() && !ids[..n].contains(&sid) {
                ids[n] = sid;
                n += 1;
            }
        }
    }
    publish_ids(&ids[..n]);
}

fn publish_ids(ids: &[u16]) {
    for (i, slot) in CUSTOM_IDS.iter().enumerate() {
        slot.store(ids.get(i).copied().unwrap_or(0) as u32, Ordering::Relaxed);
    }
    CUSTOM_COUNT.store(ids.len().min(CUSTOM_IDS.len()) as u32, Ordering::Release);
}

/// Installs the wave player hook (once). Returns the failure reason when the
/// game build or another hook does not match.
pub fn install() -> Result<(), String> {
    if INSTALLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    if let Some(reason) = ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Err(reason);
    }
    let fail = |reason: String| -> Result<(), String> {
        *ERROR.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason.clone());
        Err(reason)
    };
    let Some(image) = image::base() else {
        return fail("game image not found".to_string());
    };
    let slot = image + VT_WAVE_PLAYER_RVA;
    let want = image + FN_GENERATE_RVA;
    unsafe {
        let cur = rq(slot);
        if cur != want {
            return fail(format!(
                "wave player vtable slot 0 is image+{:#x} (want image+{FN_GENERATE_RVA:#x})",
                cur.wrapping_sub(image)
            ));
        }
    }
    IMAGE.store(image, Ordering::SeqCst);
    SLOT.store(slot, Ordering::SeqCst);
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut old = PAGE_PROTECTION_FLAGS(0);
        if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old).is_err() {
            return fail("VirtualProtect failed on the wave player vtable".to_string());
        }
        std::ptr::write_volatile(slot as *mut usize, generate_hook as *const () as usize);
        let mut tmp = PAGE_PROTECTION_FLAGS(0);
        let _ = VirtualProtect(slot as *const _, 8, old, &mut tmp);
        let _ = FlushInstructionCache(GetCurrentProcess(), Some(slot as *const _), 8);
    }
    #[cfg(not(windows))]
    {
        let _ = slot;
        return fail("radio injection is Windows-only".to_string());
    }
    INSTALLED.store(true, Ordering::SeqCst);
    refresh_stations();
    Ok(())
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// Route the ring to `token` (its audio track); resets the ring.
pub fn set_owner(token: u64) {
    reset_ring();
    OWNER.store(token, Ordering::Release);
}

/// Stop routing for `token` (no-op when another track owns the ring now).
pub fn clear_owner(token: u64) {
    if OWNER.compare_exchange(token, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
        reset_ring();
    }
}

/// True when `token`'s decoded frames are being routed right now.
pub fn owns(token: u64) -> bool {
    OWNER.load(Ordering::Relaxed) == token
}

/// Clears the ring (track changed / routed off).
pub fn reset_ring() {
    PRIMED.store(false, Ordering::Relaxed);
    W.store(0, Ordering::Relaxed);
    R.store(0, Ordering::Relaxed);
}

/// One stereo frame (48 kHz, post loudness normalization) from the audio
/// thread. Ignored when nobody owns the ring.
pub fn push_frame(l: f32, r: f32) {
    if OWNER.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut w = W.load(Ordering::Relaxed);
    let at = (w as usize & (NFR - 1)) * 2;
    RING[at].store(l.to_bits(), Ordering::Relaxed);
    RING[at + 1].store(r.to_bits(), Ordering::Relaxed);
    w = w.wrapping_add(1);
    W.store(w, Ordering::Release);
}

/// Build the 256-frame block for one tick from the ring (or silence).
unsafe fn build(blk: &mut [f32; FRAMES * 3]) {
    let w = W.load(Ordering::Acquire);
    let mut r = R.load(Ordering::Relaxed);
    let mut avail = w.wrapping_sub(r);
    let mut ok = false;
    if OWNER.load(Ordering::Relaxed) == 0 || avail > NFR as u32 {
        r = w;
        PRIMED.store(false, Ordering::Relaxed);
    } else {
        if avail > HIGH {
            r = w.wrapping_sub(PREROLL);
            avail = PREROLL;
        }
        if !PRIMED.load(Ordering::Relaxed) && avail >= PREROLL {
            PRIMED.store(true, Ordering::Relaxed);
        }
        if PRIMED.load(Ordering::Relaxed) {
            if avail >= FRAMES as u32 {
                ok = true;
            } else {
                PRIMED.store(false, Ordering::Relaxed);
                UNDERRUNS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    if ok {
        for k in 0..FRAMES {
            let at = ((r as usize + k) & (NFR - 1)) * 2;
            let l = f32::from_bits(RING[at].load(Ordering::Relaxed));
            let rr = f32::from_bits(RING[at + 1].load(Ordering::Relaxed));
            blk[k] = l;
            blk[FRAMES + k] = rr;
            blk[2 * FRAMES + k] = (l + rr) * 0.5;
        }
        r = r.wrapping_add(FRAMES as u32);
        BLOCKS.fetch_add(1, Ordering::Relaxed);
    } else {
        blk.fill(0.0);
    }
    R.store(r, Ordering::Relaxed);
}

/// Overwrites the wave player's mixer buffers with our block (or silence).
/// Called on the game's audio mixer thread after the game's own GenerateFrame.
/// The outgoing wave player of a song change: two of ours in the tick with
/// different headroom (different songs), and one of them the one that played
/// alone before. `0` when there is none.
fn outgoing(n: u32, wp: [usize; 2], hb: [u32; 2], solo: usize, gap: bool) -> usize {
    let real = |b: u32| {
        let h = f32::from_bits(b);
        h.is_finite() && h.abs() <= HEADROOM_MAX
    };
    if gap || n != 2 || solo == 0 || wp[0] == wp[1] || hb[0] == hb[1] || !real(hb[0]) || !real(hb[1]) {
        return 0;
    }
    if wp[0] == solo {
        wp[0]
    } else if wp[1] == solo {
        wp[1]
    } else {
        0
    }
}

/// The tick's builder, before its block: turns the previous tick's wave
/// players into this tick's [`MUTE_WP`] / [`SOLO_WP`].
unsafe fn close_tick(tick: u32) {
    let at = TICK_AT.swap(tick, Ordering::Relaxed);
    let n = TICK_N.swap(0, Ordering::Relaxed);
    let gap = tick.wrapping_sub(at) > 1;
    let wp = [
        TICK_WP[0].load(Ordering::Relaxed),
        TICK_WP[1].load(Ordering::Relaxed),
    ];
    let hb = [
        TICK_H[0].load(Ordering::Relaxed),
        TICK_H[1].load(Ordering::Relaxed),
    ];
    let solo = SOLO_WP.load(Ordering::Relaxed);
    let out = outgoing(n, wp, hb, solo, gap);
    if gap {
        SOLO_WP.store(0, Ordering::Relaxed);
    } else if n == 1 {
        SOLO_WP.store(wp[0], Ordering::Relaxed);
    }
    if n >= 2 {
        OVERLAPS.fetch_add(1, Ordering::Relaxed);
    }
    MUTE_WP.store(out, Ordering::Relaxed);
}

/// Overwrites the wave player's mixer buffers with our block (or silence).
/// Called on the game's audio mixer thread after the game's own GenerateFrame.
unsafe fn replace(wp: usize) {
    let sid = unsafe { rw(wp + WP_SOUND_ID) };
    if sid == 0xffff || !is_custom_sid(sid) {
        return;
    }
    HITS.fetch_add(1, Ordering::Release);
    let image = IMAGE.load(Ordering::Relaxed);
    if image == 0 {
        return;
    }
    let g = unsafe { rq(image + G_OUT_RVA) };
    if g == 0 {
        return;
    }
    let ob = unsafe { rq(g + OUT_BUFS) };
    if ob == 0 {
        return;
    }
    let a = unsafe { rq(image + G_AUDIO_RVA) };
    if a == 0 {
        return;
    }
    let tick = unsafe { rd(a + AUDIO_TICK) };
    // The game will play this wave player at -headroom: raise our block by it.
    let h = unsafe { std::ptr::read_unaligned((wp + WP_HEADROOM) as *const f32) };
    let cell = BLK.0.get();
    let par = (tick & 1) as usize;
    let old = CLOCK.load(Ordering::Acquire);
    let mut lost = false;
    if old != tick
        && CLOCK
            .compare_exchange(old, tick, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    {
        unsafe { close_tick(tick) };
        unsafe { build(&mut (*cell)[par]) };
        READY.store(tick, Ordering::Release);
    } else if READY.load(Ordering::Acquire) != tick {
        // Another wave player of the station is building this tick's block:
        // wait for it (microseconds); if that takes too long this wave player
        // gets silence (the shared block belongs to the builder).
        let mut n = 0;
        while READY.load(Ordering::Acquire) != tick {
            n += 1;
            if n > 20000 {
                lost = true;
                break;
            }
            std::hint::spin_loop();
        }
    }
    if !lost {
        let i = TICK_N.fetch_add(1, Ordering::Relaxed) as usize;
        if i < TICK_WP.len() {
            TICK_WP[i].store(wp, Ordering::Relaxed);
            TICK_H[i].store(h.to_bits(), Ordering::Relaxed);
        }
    }
    // While the station's next song starts the game runs two of its wave
    // players at once (the outgoing one and the new one): only the one that
    // was playing before is silenced, the new one gets our block (never both
    // of them, or our audio would be doubled).
    let muted = !lost && wp == MUTE_WP.load(Ordering::Relaxed);
    if muted {
        MUTED.fetch_add(1, Ordering::Relaxed);
    }
    let blk: &[f32; FRAMES * 3] = if lost || muted {
        &SILENT
    } else {
        unsafe { &(*cell)[par] }
    };
    let hg = if h.is_finite() && h.abs() <= HEADROOM_MAX {
        10f32.powf(h / 20.0)
    } else {
        1.0
    };
    let ch = (unsafe { rw(wp + WP_CHANNELS) } as usize).min(8);
    for i in 0..ch {
        let slot = unsafe { rw(wp + WP_SLOTS + 2 * i) };
        if slot == 0xffff {
            continue;
        }
        let src = if ch == 1 {
            &blk[2 * FRAMES..3 * FRAMES]
        } else {
            &blk[(i & 1) * FRAMES..(i & 1) * FRAMES + FRAMES]
        };
        let dst = (ob + slot as usize * 0x400) as *mut f32;
        for (k, v) in src.iter().enumerate() {
            unsafe { *dst.add(k) = v * hg };
        }
    }
}

/// Slot 0 of the wave player vtable. The game's answer (`rax`) passes through.
unsafe extern "system" fn generate_hook(wp: usize) -> usize {
    let image = IMAGE.load(Ordering::Relaxed);
    let orig: unsafe extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(image + FN_GENERATE_RVA) };
    let r = unsafe { orig(wp) };
    CALLS.fetch_add(1, Ordering::Relaxed);
    if r & 0xff != 0 {
        unsafe { replace(wp) };
    }
    r
}

/// A status snapshot for logs / the dev page.
pub fn status_json() -> String {
    let sids: Vec<String> = {
        let n = CUSTOM_COUNT.load(Ordering::Acquire) as usize;
        (0..n.min(CUSTOM_IDS.len()))
            .map(|i| format!("{}", CUSTOM_IDS[i].load(Ordering::Relaxed)))
            .collect()
    };
    let err = ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let queued = W.load(Ordering::Relaxed).wrapping_sub(R.load(Ordering::Relaxed)) as u64;
    let adopt = ADOPT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    format!(
        "{{\"installed\":{},\"owner\":{},\"sids\":[{}],\"calls\":{},\"hits\":{},\"blocks\":{},\"underruns\":{},\"muted\":{},\"overlaps\":{},\"queued_ms\":{:.1},\"clone\":{},\"swaps\":{},\"text_hook\":{},\"song_key\":{},\"artist_key\":{},\"adopt\":\"{}\"{}}}",
        INSTALLED.load(Ordering::Relaxed),
        OWNER.load(Ordering::Relaxed) != 0,
        sids.join(","),
        CALLS.load(Ordering::Relaxed),
        HITS.load(Ordering::Relaxed),
        BLOCKS.load(Ordering::Relaxed),
        UNDERRUNS.load(Ordering::Relaxed),
        MUTED.load(Ordering::Relaxed),
        OVERLAPS.load(Ordering::Relaxed),
        queued as f64 * 1000.0 / SR as f64,
        CLONE.load(Ordering::Relaxed),
        SWAPS.load(Ordering::Relaxed),
        TEXT_HOOKED.load(Ordering::Relaxed),
        SONG_KEY.load(Ordering::Relaxed),
        ARTIST_KEY.load(Ordering::Relaxed),
        adopt,
        match err {
            Some(e) => format!(",\"error\":{e:?}"),
            None => String::new(),
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_station_ids_are_matched_and_owner_gates_frames() {
        publish_ids(&[0x23, 0x24]);
        assert!(is_custom_sid(0x23));
        assert!(is_custom_sid(0x24));
        assert!(!is_custom_sid(0x25));
        assert!(!is_custom_sid(0xffff));

        reset_ring();
        OWNER.store(0, Ordering::Relaxed);
        push_frame(0.5, -0.5);
        assert_eq!(W.load(Ordering::Relaxed), 0, "no owner: frames are dropped");

        let token = next_token();
        set_owner(token);
        assert!(owns(token));
        assert!(!owns(token + 1));
        let mut blk = [0.0f32; FRAMES * 3];
        unsafe { build(&mut blk) };
        assert!(blk.iter().all(|s| *s == 0.0), "nothing queued: silence");
        // 60 ms of frames prime the block.
        for i in 0..PREROLL {
            let v = i as f32 / PREROLL as f32;
            push_frame(v, -v);
        }
        unsafe { build(&mut blk) };
        assert!(blk[1] > 0.0 && blk[FRAMES + 1] < 0.0);
        assert_eq!(blk[2 * FRAMES + 1], (blk[1] + blk[FRAMES + 1]) * 0.5);
        assert!(BLOCKS.load(Ordering::Relaxed) > 0);

        clear_owner(token);
        assert!(!owns(token));
        clear_owner(token); // no-op
        publish_ids(&[]);
        assert!(!is_custom_sid(0x23));
    }

    #[test]
    fn status_json_has_the_diagnostic_fields() {
        let s = status_json();
        assert!(s.contains("\"installed\":"));
        assert!(s.contains("\"sids\":["));
        assert!(s.contains("\"queued_ms\":"));
        assert!(s.contains("\"clone\":"));
        assert!(s.contains("\"swaps\":"));
    }

    #[test]
    fn asset_len_stops_at_the_marker() {
        let mut a = vec![0u8; 0x100];
        assert_eq!(asset_len(&a), 0x100, "no marker: the whole block");
        a[0x30] = 0x10;
        a[0x32] = 0xa0;
        a[0x33] = 0xaa;
        a[0x34] = 0xaa;
        assert_eq!(asset_len(&a), 0x30);
        let mut b = vec![0u8; 12];
        b.extend_from_slice(&[0x10, 0x00, 0xa0, 0xaa, 0xaa]);
        assert_eq!(asset_len(&b), b.len(), "the scan stops before the last 5 bytes");
    }

    #[test]
    fn outgoing_is_the_previous_solo_wave_player() {
        let (a, b) = (0x1000usize, 0x2000usize);
        let h1 = (-6.0f32).to_bits();
        let h2 = (-12.0f32).to_bits();
        assert_eq!(outgoing(2, [a, b], [h1, h2], a, false), a);
        assert_eq!(outgoing(2, [a, b], [h1, h2], b, false), b);
        assert_eq!(outgoing(2, [a, b], [h1, h2], 0, false), 0);
        assert_eq!(outgoing(2, [a, a], [h1, h2], a, false), 0);
        assert_eq!(outgoing(2, [a, b], [h1, h1], a, false), 0, "same song: both keep our audio");
        assert_eq!(outgoing(2, [a, b], [h1, h2], a, true), 0, "gap: none");
        assert_eq!(outgoing(1, [a, 0], [h1, 0], a, false), 0);
    }
}
