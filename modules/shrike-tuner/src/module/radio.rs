//! The game's radio (`AUDIO::` natives) read through the game table Core
//! hands `srk_module_create2`: what the player's radio is playing right now,
//! and the station controls.
//!
//! Native hashes are VISE 1.0.2.1 (`VISE-main/docs/re-deep/explosions-radio-weapons-1.0.2.1.md`).
//! Two things differ from GTA V and matter here: every radio native takes or
//! returns a 32-bit lowercase JOAAT32 station hash (no station strings exist
//! — the station list is data-driven), and the track natives take the
//! station hash, not the player. The track text natives answer a text label
//! hash (`i32`, not a string pointer); VISE's `VISE::_GET_TEXT_LABEL` turns
//! that label into the game's words.
//!
//! Every call here must run on the game's script thread (Core calls `tick`
//! and the module `call`s there); the worker thread never touches this.

use srk_abi::*;
use shrike_common::json::{self, Json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use super::command::Update;

// VISE 1.0.2.1 native hashes.
/// `PLAYER::GET_PLAYER_PED(player)` -> entity handle.
const GET_PLAYER_PED: u64 = 0x2DFE_46C8_D8A0_DAA1;
/// `VEHICLE::GET_VEHICLE_PED_IS_USING(ped)` -> vehicle handle (0 when on foot).
const PED_VEHICLE: u64 = 0xE5D1_5782_9F6B_52FE;
/// `ENTITY::DOES_ENTITY_EXIST(entity)` -> BOOL.
const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
/// `AUDIO::_GET_LOCAL_PLAYER_RADIO_IS_ON()` -> BOOL.
const RADIO_IS_ON: u64 = 0x5B3F_2FC4_B516_FABC;
/// `AUDIO::_GET_ENTITY_RADIO_IS_ON(entity, checkAudible)` -> BOOL.
const ENTITY_RADIO_IS_ON: u64 = 0x2D6C_7D8A_7350_6B74;
/// `AUDIO::IS_RADIO_RETUNING()` -> BOOL (true while a station change settles).
const IS_RADIO_RETUNING: u64 = 0xB5DE_B19A_5EAE_58C6;
/// `AUDIO::_GET_PLAYER_RADIO_STATION_HASH()` -> u32 JOAAT32 (0 = off).
const STATION_HASH: u64 = 0x0329_D4DB_2FC4_C2D5;
/// `AUDIO::_GET_ENTITY_RADIO_STATION(entity)` -> u32 JOAAT32 (0 = none).
const ENTITY_RADIO_STATION: u64 = 0x3834_62BD_52AD_0E50;
/// `AUDIO::_GET_ENTITY_TUNED_RADIO_STATION(entity)` -> u32 JOAAT32.
const ENTITY_TUNED_STATION: u64 = 0x54A9_D57A_BE78_4094;
/// `AUDIO::GET_PLAYER_RADIO_STATION_INDEX()` -> i32 (0xFF = off).
const STATION_INDEX: u64 = 0x3F95_236C_1750_883B;
/// `AUDIO::DOES_PLAYER_VEH_HAVE_RADIO()` -> BOOL.
const PLAYER_VEH_HAS_RADIO: u64 = 0x0045_375E_EF69_681D;
/// `AUDIO::_REMOVE_ENTITY_RADIO_OVERRIDE(entity)` -> BOOL.
const REMOVE_ENTITY_OVERRIDE: u64 = 0xA39D_75E2_5DCB_8010;
/// `AUDIO::GET_NUM_UNLOCKED_RADIO_STATIONS()` -> i32.
const NUM_STATIONS: u64 = 0xAF1F_E218_0E9D_F134;
/// `AUDIO::GET_RADIO_STATION_NAME(index)` -> u32 JOAAT32 station hash
/// (VISE returns the hash, not a string as GTA V did).
const STATION_NAME: u64 = 0xFB93_5746_4D71_35EA;
/// `AUDIO::GET_CURRENT_TRACK_SOUND_NAME(stationHash)` -> u32 track sound hash.
const TRACK_SOUND_NAME: u64 = 0x82C1_2348_BE8E_F532;
/// `AUDIO::_GET_CURRENT_TRACK_DURATION(stationHash)` -> f32 seconds.
const TRACK_DURATION: u64 = 0xBD16_1DCE_A282_7A85;
/// `AUDIO::_GET_CURRENT_TRACK_TIME(stationHash)` -> f32 seconds.
const TRACK_TIME: u64 = 0x9F04_FC8D_DB7D_C4CA;
/// `AUDIO::_FIND_ENTITY_RADIO_SONG_TEXT(entity)` -> i32 text label hash
/// (VISE 1.0.2.1 `h->i32`; not a string pointer).
const TRACK_SONG_TEXT: u64 = 0x2698_153D_BC2B_0B9A;
/// `AUDIO::_FIND_ENTITY_RADIO_ARTIST_TEXT(entity)` -> i32 text label hash
/// (VISE 1.0.2.1 `h->i32`; not a string pointer).
const TRACK_ARTIST_TEXT: u64 = 0x4561_E0BA_4D1C_E9CA;
/// `AUDIO::_CHANGE_ENTITY_RADIO_STATION(entity, stationHash, p2, p3)` -> BOOL.
const CHANGE_STATION: u64 = 0xBB47_85FF_35F1_69D8;
/// `AUDIO::SKIP_RADIO_FORWARD()` — skips 300.0 s into the current track.
const SKIP_FORWARD: u64 = 0x71D1_63DA_9224_4226;
/// `AUDIO::_SKIP_RADIO_CURRENT_TRACK_TO_TIME(stationHash, seconds)` -> BOOL.
const TRACK_SEEK: u64 = 0xB5F3_6A82_7459_0B89;
/// `AUDIO::_TURN_PLAYER_RADIO_ON(immediate)` -> BOOL.
const TURN_RADIO_ON: u64 = 0x5F75_7FE3_CEA9_DC72;
/// `AUDIO::_TURN_PLAYER_RADIO_OFF(immediate)` -> void.
const TURN_RADIO_OFF: u64 = 0xCCF4_C8D9_84F8_8D22;
/// `AUDIO::_TURN_ENTITY_RADIO_ON(entity, flag)` -> BOOL.
const TURN_ENTITY_RADIO_ON: u64 = 0x31B0_1D2D_A84E_FE7B;
/// `AUDIO::_TURN_ENTITY_RADIO_OFF(entity, flag)` -> BOOL.
const TURN_ENTITY_RADIO_OFF: u64 = 0xE762_788D_9217_7600;
/// `VISE::_GET_TEXT_LABEL(label, out, size)` -> i32: VISE's own native
/// (hash `"VISETXLG"`, `text_labels.hpp`): writes the game's words for the
/// text label hash `label` into `out` (NUL-terminated UTF-8, game's
/// language, mod overrides left out) and returns their byte length; 0 when
/// the label is not loaded or does not fit `size` (at most 511 bytes).
const GET_TEXT_LABEL: u64 = 0x5649_5345_5458_4C47;

/// The station hash the game answers when the radio is off (`joaat32("OFF")`,
/// the one station identifier the binary hardcodes).
pub const OFF_STATION: u32 = 0x077E_9145;

/// VISE names a station added through the host's game UI table with a
/// text-hook hash: its first slot is `0x4C415251` and the pool is 256 slots
/// (`VISE-main/core/src/game_ui.cpp`, `text_hash_base = 0x4C415250`). A
/// station hash in this range is one the host added (ours), not a stock
/// station.
pub const CUSTOM_STATION_FIRST: u32 = 0x4C41_5251;
pub const CUSTOM_STATION_LAST: u32 = 0x4C41_5350;

/// True when `hash` is a station added through the host's game UI table
/// (a custom station, not one of the game's own).
pub fn is_custom_station(hash: u32) -> bool {
    (CUSTOM_STATION_FIRST..=CUSTOM_STATION_LAST).contains(&hash)
}

/// The words a `VISE::_GET_TEXT_LABEL` answer put in `buf`: its returned
/// length, capped to the buffer and cut at a NUL. Empty for a `<= 0` length.
fn label_bytes(buf: &[u8], len: i32) -> &[u8] {
    if len <= 0 {
        return &[];
    }
    let capped = (len as usize).min(buf.len());
    let bytes = &buf[..capped];
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(capped);
    &bytes[..end]
}

/// Game words carry inline markup such as `~fo|FontName=$font7~` (font),
/// `~r~` / `~HUD_COLOUR_WHITE~` (colour), `~n~` (newline) and `~s~` (reset).
/// Strip those `~...~` tags, turn control characters into spaces, collapse
/// whitespace and trim, so the UI and the media flyout get plain text.
pub fn clean_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '~'
            && let Some(end) = (i + 1..chars.len().min(i + 65)).find(|&j| chars[j] == '~')
        {
            let tag: String = chars[i + 1..end].iter().collect();
            if tag.len() <= 64
                && tag.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, '|' | '$' | '_' | '.' | ' ' | '=' | '-' | '+')
                })
            {
                // A line-break tag separates words rather than joining them.
                if tag == "n" {
                    out.push(' ');
                }
                i = end + 1;
                continue;
            }
        }
        let c = chars[i];
        out.push(if c.is_control() { ' ' } else { c });
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Station names supplied alongside this module (`map.txt`, one per line:
/// `Station <hex hash> = Display Name`). The game's station list is data-driven
/// and the natives only answer hashes, so known names live here; unknown ones
/// still fall back to `Station <hash>`.
///
/// A `##点播` section marks hashes that all share one FM slot (every Podcast
/// entry resolves to the same station): those names are shown for display only
/// and must never be tuned from Shrike Music.
struct StationMap {
    names: BTreeMap<u32, &'static str>,
    shared: BTreeSet<u32>,
}

fn station_map() -> &'static StationMap {
    static MAP: OnceLock<StationMap> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut names = BTreeMap::new();
        let mut shared = BTreeSet::new();
        let mut in_shared = false;
        for line in include_str!("map.txt").lines() {
            let line = line.trim();
            if line.starts_with("##") {
                in_shared = line.contains("点播");
                continue;
            }
            let Some((left, right)) = line.split_once('=') else { continue };
            let left = left.trim();
            let Some(hex) = left.strip_prefix("Station ").or_else(|| left.strip_prefix("station "))
            else {
                continue;
            };
            if let Ok(hash) = u32::from_str_radix(hex.trim(), 16) {
                let name = right.trim();
                if !name.is_empty() {
                    names.insert(hash, name);
                }
                if in_shared {
                    shared.insert(hash);
                }
            }
        }
        StationMap { names, shared }
    })
}

/// True when `hash` is one of the shared-FM stations listed under `##点播` in
/// `map.txt`: display its name, never offer it as a tunable station.
pub fn is_display_only(hash: u32) -> bool {
    station_map().shared.contains(&hash)
}

/// The app name the radio is published as (the Windows flyout shows it).
pub const APP: &str = "Shrike Radio";

/// What the game's radio is doing right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The player's radio is on.
    pub on: bool,
    /// The station's JOAAT32 hash (0 / [`OFF_STATION`] when off).
    pub station_hash: u32,
    /// The playing track's sound hash ([`TRACK_SOUND_NAME`]), 0 when the game
    /// has none for the station (talk radio, custom stations).
    pub track_key: u32,
    pub song: String,
    pub artist: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// The game is mid station change: the rest of the reading is not settled.
    pub retuning: bool,
}

impl State {
    /// True when the part the flyout cares about changed (a new track, a new
    /// station, on/off): a timeline-only change must not re-push the tags.
    pub fn track_changed(&self, other: &State) -> bool {
        // The sound hash is the reliable "same track" key when both readings
        // have one; the text natives are only compared otherwise.
        let sound_changed = self.track_key != 0
            && other.track_key != 0
            && self.track_key != other.track_key;
        self.on != other.on
            || self.station_hash != other.station_hash
            || sound_changed
            || self.song != other.song
            || self.artist != other.artist
    }

    /// The `Update` the worker publishes for this state.
    pub fn update(&self) -> Update {
        let station = station_label(self.station_hash);
        Update {
            title: if self.song.is_empty() { station.clone() } else { self.song.clone() },
            artist: self.artist.clone(),
            album: station,
            status: if self.on { "playing" } else { "stopped" }.to_string(),
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            cover: String::new(),
            app: APP.to_string(),
        }
    }
}

/// The station's best display name: the known names from `map.txt`, or the
/// hash as `Station XXXXXXXX` when the game's data-driven station list has no
/// entry for it here.
pub fn station_label(hash: u32) -> String {
    if hash == 0 || hash == OFF_STATION {
        "Radio Off".to_string()
    } else if let Some(name) = station_map().names.get(&hash) {
        clean_text(name)
    } else {
        format!("Station {hash:08X}")
    }
}

/// Read-only snapshot of the 1.0.2.1 player/entity radio natives. Logged on
/// state changes so the three contexts (in a vehicle, on foot without a
/// headset, on foot with a headset) can be told apart from the game's own
/// answers alone — the game has no "is headset on" native.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub has_ped: bool,
    pub in_vehicle: bool,
    pub player_veh_has_radio: bool,
    pub local_radio_is_on: bool,
    pub station_hash: u32,
    pub station_index: i32,
    pub entity_radio_is_on: bool,
    pub entity_station: u32,
    pub entity_tuned_station: u32,
}

impl Probe {
    fn context(&self) -> &'static str {
        if self.in_vehicle {
            "vehicle"
        } else if self.local_radio_is_on || self.entity_radio_is_on {
            "foot-radio"
        } else {
            "foot"
        }
    }
}

/// The result of trying to force the game's FM radio on: the before/after
/// probes plus the answer of each native call, so a failed attempt is
/// explainable from `vise.log` rather than a bare "not taken".
#[derive(Clone, Debug, PartialEq)]
pub struct ForceOn {
    pub before: Probe,
    pub after: Probe,
    /// `(forceOrImmediate arg, native BOOL answer, RADIO_IS_ON observed after)`.
    pub player_turns: Vec<(bool, Option<bool>, bool)>,
    /// `(flag arg, native BOOL answer, ENTITY_RADIO_IS_ON observed after)`.
    pub entity_turns: Vec<(bool, Option<bool>, bool)>,
}

impl ForceOn {
    pub fn taken(&self) -> bool {
        self.after.local_radio_is_on || self.after.entity_radio_is_on
    }
}

/// One `_CHANGE_ENTITY_RADIO_STATION` attempt, kept for `vise.log`.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneAttempt {
    pub role: &'static str,
    pub p2: bool,
    pub p3: bool,
    pub answer: Option<bool>,
    pub tuned: bool,
}

/// The full picture of a station switch: probes before/after, whether turning
/// the radio on took, the override removal answer, and each native answer.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneReport {
    pub hash: u32,
    pub before: Probe,
    pub on_taken: bool,
    pub remove_override: Option<bool>,
    pub attempts: Vec<TuneAttempt>,
    pub after: Probe,
}

impl TuneReport {
    pub fn taken(&self) -> bool {
        self.after.station_hash == self.hash
            || self.after.entity_station == self.hash
            || self.after.entity_tuned_station == self.hash
            || self
                .attempts
                .iter()
                .any(|a| a.answer == Some(true) || a.tuned)
    }
}

fn yn(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

fn opt_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "1",
        Some(false) => "0",
        None => "err",
    }
}

/// The compact fields shared by the periodic probe log and the force log.
pub fn probe_fields(p: &Probe) -> String {
    format!(
        "ctx={} veh={} local_on={} hash={:08X} idx={} ent_on={} ent_station={:08X} ent_tuned={:08X}",
        p.context(),
        yn(p.player_veh_has_radio),
        yn(p.local_radio_is_on),
        p.station_hash,
        p.station_index,
        yn(p.entity_radio_is_on),
        p.entity_station,
        p.entity_tuned_station
    )
}

/// One line for `vise.log` whenever the read-only probe changes.
pub fn probe_log_line(p: &Probe) -> String {
    format!("radio probe: {}", probe_fields(p))
}

/// One line for `vise.log` explaining every FM force-on attempt.
pub fn force_on_log_line(result: &ForceOn) -> String {
    let turns = |items: &[(bool, Option<bool>, bool)]| {
        items
            .iter()
            .map(|(arg, answer, on)| {
                format!(
                    "{}(ans={},on={})",
                    yn(*arg),
                    opt_bool(*answer),
                    yn(*on)
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!(
        "radio force_on: before[{}] player[{}] entity[{}] after[{}] taken={}",
        probe_fields(&result.before),
        turns(&result.player_turns),
        turns(&result.entity_turns),
        probe_fields(&result.after),
        yn(result.taken())
    )
}

/// One line for `vise.log` explaining every station-switch attempt.
pub fn tune_log_line(r: &TuneReport) -> String {
    let attempts = r
        .attempts
        .iter()
        .map(|a| {
            format!(
                "{}({},{},ans={},tuned={})",
                a.role,
                yn(a.p2),
                yn(a.p3),
                opt_bool(a.answer),
                yn(a.tuned)
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "radio tune: hash={:08X} on={} rm_override={} before[{}] attempts[{}] after[{}] taken={}",
        r.hash,
        yn(r.on_taken),
        opt_bool(r.remove_override),
        probe_fields(&r.before),
        attempts,
        probe_fields(&r.after),
        yn(r.taken())
    )
}

/// The JSON shape `radio_probe` answers with.
pub fn probe_json(p: &Probe) -> String {
    let mut map = BTreeMap::new();
    map.insert("ok".to_string(), Json::Bool(true));
    map.insert("context".to_string(), Json::Str(p.context().to_string()));
    map.insert("has_ped".to_string(), Json::Bool(p.has_ped));
    map.insert("in_vehicle".to_string(), Json::Bool(p.in_vehicle));
    map.insert("player_veh_has_radio".to_string(), Json::Bool(p.player_veh_has_radio));
    map.insert("local_radio_is_on".to_string(), Json::Bool(p.local_radio_is_on));
    map.insert("station_hash".to_string(), Json::Number(f64::from(p.station_hash)));
    map.insert("station_label".to_string(), Json::Str(station_label(p.station_hash)));
    map.insert("station_index".to_string(), Json::Number(f64::from(p.station_index)));
    map.insert("entity_radio_is_on".to_string(), Json::Bool(p.entity_radio_is_on));
    map.insert("entity_station".to_string(), Json::Number(f64::from(p.entity_station)));
    map.insert("entity_tuned_station".to_string(), Json::Number(f64::from(p.entity_tuned_station)));
    json::stringify(&Json::Object(map))
}

/// The game table as a radio surface. A validated copy of the prefix Core
/// filled (the table only ever grows by appending); `None` when there is no
/// table or it is not an ABI this module understands.
pub struct Radio {
    api: SrkGameApiV1,
}

impl Radio {
    /// C ABI boundary: `api` is null-checked before the deref, so the clippy
    /// lint is a false positive.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn new(api: *const SrkGameApiV1) -> Option<Self> {
        if api.is_null() {
            return None;
        }
        let size = unsafe { (*api).size } as usize;
        // SAFETY: plain data (integers, raw pointers, `Option<fn>`).
        let mut table: SrkGameApiV1 = unsafe { std::mem::zeroed() };
        let base = std::mem::offset_of!(SrkGameApiV1, native) + std::mem::size_of_val(&table.native);
        if size < base {
            return None;
        }
        // SAFETY: the host filled `size` bytes and `base <= size`; never more
        // than the table this module knows.
        unsafe {
            std::ptr::copy_nonoverlapping(
                api as *const u8,
                &mut table as *mut SrkGameApiV1 as *mut u8,
                size.min(std::mem::size_of::<SrkGameApiV1>()),
            );
        }
        if table.abi_major != SRK_ABI_MAJOR || table.native.is_none() {
            return None;
        }
        Some(Self { api: table })
    }

    /// One native call on the script thread; `None` when the call failed.
    fn call(&self, hash: u64, args: NativeArgs) -> Option<NativeResult> {
        let native = self.api.native?;
        let slots = args.slots();
        let mut returns = [0u64; SRK_NATIVE_MAX_RETURNS as usize];
        let status = native(
            self.api.ctx,
            hash,
            slots.as_ptr(),
            slots.len() as u32,
            returns.as_mut_ptr(),
        );
        (status == SRK_NATIVE_OK).then(|| NativeResult::from_slots(&returns))
    }

    /// The player's ped handle, when the game answers.
    fn player_ped(&self) -> Option<(u64, u64)> {
        let ped = self.call(GET_PLAYER_PED, NativeArgs::new().i32(0))?.handle();
        if ped == (0, 0) {
            return None;
        }
        if !self
            .call(DOES_ENTITY_EXIST, NativeArgs::new().handle(ped.0, ped.1))?
            .bool()
        {
            return None;
        }
        Some(ped)
    }

    /// The entity whose radio the player is hearing: the vehicle they are in
    /// when they are in one (the game tunes the vehicle's audio entity), the
    /// ped otherwise.
    fn radio_entity(&self) -> Option<(u64, u64)> {
        let ped = self.player_ped()?;
        let vehicle =
            self.call(PED_VEHICLE, NativeArgs::new().handle(ped.0, ped.1)).map(|r| r.handle());
        if let Some(veh) = vehicle
            && veh != (0, 0)
            && self
                .call(DOES_ENTITY_EXIST, NativeArgs::new().handle(veh.0, veh.1))
                .is_some_and(|r| r.bool())
        {
            return Some(veh);
        }
        Some(ped)
    }

    /// Zero-risk read of the player/entity radio natives, for determining the
    /// radio context before trying to force anything on.
    pub fn probe(&self) -> Probe {
        let ped = self.player_ped();
        let entity = self.radio_entity();
        let in_vehicle = ped.is_some() && entity.is_some() && entity != ped;
        let mut out = Probe {
            has_ped: ped.is_some(),
            in_vehicle,
            player_veh_has_radio: self
                .call(PLAYER_VEH_HAS_RADIO, NativeArgs::new())
                .map(|r| r.bool())
                .unwrap_or(false),
            local_radio_is_on: self
                .call(RADIO_IS_ON, NativeArgs::new())
                .map(|r| r.bool())
                .unwrap_or(false),
            station_hash: self
                .call(STATION_HASH, NativeArgs::new())
                .map(|r| r.u32())
                .unwrap_or(0),
            station_index: self
                .call(STATION_INDEX, NativeArgs::new())
                .map(|r| r.i32())
                .unwrap_or(0xFF),
            ..Probe::default()
        };
        if let Some(e) = entity {
            out.entity_radio_is_on = self
                .call(ENTITY_RADIO_IS_ON, NativeArgs::new().handle(e.0, e.1).bool(true))
                .map(|r| r.bool())
                .unwrap_or(false);
            out.entity_station = self
                .call(ENTITY_RADIO_STATION, NativeArgs::new().handle(e.0, e.1))
                .map(|r| r.u32())
                .unwrap_or(0);
            out.entity_tuned_station = self
                .call(ENTITY_TUNED_STATION, NativeArgs::new().handle(e.0, e.1))
                .map(|r| r.u32())
                .unwrap_or(0);
        }
        out
    }

    /// Tries `_TURN_PLAYER_RADIO_ON` (and the entity equivalent) with both
    /// BOOL values, checking `RADIO_IS_ON` / `ENTITY_RADIO_IS_ON` after each
    /// call. The reverse-engineered signature calls the argument
    /// `forceOrImmediate`, so both meanings are worth probing on foot without
    /// a headset; every native answer is kept for `vise.log`.
    pub fn force_on(&self) -> ForceOn {
        let before = self.probe();
        let mut player_turns = Vec::new();
        for arg in [true, false] {
            let answer = self
                .call(TURN_RADIO_ON, NativeArgs::new().bool(arg))
                .map(|r| r.bool());
            let observed = self
                .call(RADIO_IS_ON, NativeArgs::new())
                .map(|r| r.bool())
                .unwrap_or(false);
            player_turns.push((arg, answer, observed));
            if observed {
                break;
            }
        }
        let mut entity_turns = Vec::new();
        if let Some(entity) = self.radio_entity() {
            for arg in [true, false] {
                let answer = self
                    .call(
                        TURN_ENTITY_RADIO_ON,
                        NativeArgs::new().handle(entity.0, entity.1).bool(arg),
                    )
                    .map(|r| r.bool());
                let observed = self
                    .call(ENTITY_RADIO_IS_ON, NativeArgs::new().handle(entity.0, entity.1).bool(true))
                    .map(|r| r.bool())
                    .unwrap_or(false);
                entity_turns.push((arg, answer, observed));
                if observed {
                    break;
                }
            }
        }
        ForceOn {
            before,
            after: self.probe(),
            player_turns,
            entity_turns,
        }
    }

    /// Reads the whole radio state (a handful of natives; the tick throttles
    /// how often this runs, not this function).
    ///
    /// The in-vehicle reading comes from the vehicle's own radio emitter
    /// (`_GET_ENTITY_RADIO_*` and the entity text natives) because that is
    /// what the game actually plays; the player-level natives are the
    /// fallback when the entity natives answer nothing.
    pub fn state(&self) -> State {
        let retuning = self
            .call(IS_RADIO_RETUNING, NativeArgs::new())
            .map(|r| r.bool())
            .unwrap_or(false);
        let ped = self.player_ped();
        let entity = self.radio_entity();
        let entity_on = entity.and_then(|e| {
            self.call(ENTITY_RADIO_IS_ON, NativeArgs::new().handle(e.0, e.1).bool(true))
                .map(|r| r.bool())
        });
        let on = entity_on.unwrap_or_else(|| {
            self.call(RADIO_IS_ON, NativeArgs::new()).map(|r| r.bool()).unwrap_or(false)
        });
        let entity_station = entity.and_then(|e| {
            if !on {
                return None;
            }
            let active = self
                .call(ENTITY_RADIO_STATION, NativeArgs::new().handle(e.0, e.1))
                .map(|r| r.u32())
                .filter(|h| *h != 0);
            active.or_else(|| {
                self.call(ENTITY_TUNED_STATION, NativeArgs::new().handle(e.0, e.1))
                    .map(|r| r.u32())
                    .filter(|h| *h != 0)
            })
        });
        let station_hash = entity_station.unwrap_or_else(|| {
            self.call(STATION_HASH, NativeArgs::new()).map(|r| r.u32()).unwrap_or(0)
        });
        let active = on && station_hash != 0 && station_hash != OFF_STATION;
        let mut state = State {
            on: active,
            station_hash,
            retuning,
            ..State::default()
        };
        if !active {
            return state;
        }
        // The track natives take the station hash.
        state.track_key = self
            .call(TRACK_SOUND_NAME, NativeArgs::new().u32(station_hash))
            .map(|r| r.u32())
            .unwrap_or(0);
        let duration =
            self.call(TRACK_DURATION, NativeArgs::new().u32(station_hash)).map(|r| r.f32());
        let position = self.call(TRACK_TIME, NativeArgs::new().u32(station_hash)).map(|r| r.f32());
        if let (Some(duration), Some(position)) = (duration, position)
            && duration > 0.0
            && position >= 0.0
        {
            state.duration_ms = (duration * 1000.0) as i64;
            state.position_ms = (position.min(duration) * 1000.0) as i64;
        }
        // The text natives follow the entity whose radio is playing (they
        // answer label hashes, resolved through VISE); fall back to the
        // ped's texts when the vehicle's answer is empty.
        if let Some(ent) = entity {
            state.song = self.text_of(TRACK_SONG_TEXT, ent);
            state.artist = self.text_of(TRACK_ARTIST_TEXT, ent);
        }
        if (state.song.is_empty() || state.artist.is_empty())
            && let Some(ped) = ped
            && Some(ped) != entity
        {
            if state.song.is_empty() {
                state.song = self.text_of(TRACK_SONG_TEXT, ped);
            }
            if state.artist.is_empty() {
                state.artist = self.text_of(TRACK_ARTIST_TEXT, ped);
            }
        }
        state
    }

    /// The words behind a track-text native. The native answers a text label
    /// hash (`i32`), not a string pointer: reading it as `const char*` is an
    /// access violation (the `0x2816655F` crash). VISE's `_GET_TEXT_LABEL`
    /// resolves that label to the game's words in the game's language.
    fn text_of(&self, hash: u64, entity: (u64, u64)) -> String {
        let Some(result) = self.call(hash, NativeArgs::new().handle(entity.0, entity.1)) else {
            return String::new();
        };
        self.label_text(result.u32())
    }

    /// The game's words for the text label `label` through VISE's
    /// `VISE::_GET_TEXT_LABEL`; empty when the label is unknown (`0`), the
    /// host has no such native, or the answer does not fit.
    fn label_text(&self, label: u32) -> String {
        if label == 0 {
            return String::new();
        }
        let mut buf = [0u8; 512];
        let Some(result) = self.call(
            GET_TEXT_LABEL,
            NativeArgs::new().u32(label).ptr(buf.as_mut_ptr()).i32(buf.len() as i32),
        ) else {
            return String::new();
        };
        let bytes = label_bytes(&buf, result.i32());
        clean_text(&String::from_utf8_lossy(bytes))
    }

    /// Every unlocked station as JOAAT32 hashes, in the game's order.
    pub fn stations(&self) -> Vec<u32> {
        let Some(count) = self.call(NUM_STATIONS, NativeArgs::new()).map(|r| r.i32()) else {
            return Vec::new();
        };
        (0..count.max(0))
            .filter_map(|i| self.call(STATION_NAME, NativeArgs::new().i32(i)).map(|r| r.u32()))
            .collect()
    }

    /// Tunes the player's radio to the station `steps` away in the game's
    /// station order (`1` = next, `-1` = previous). True when the game took
    /// it.
    fn cycle(&self, steps: i32) -> bool {
        let Some(count) = self.call(NUM_STATIONS, NativeArgs::new()).map(|r| r.i32()) else {
            return false;
        };
        if count <= 0 {
            return false;
        }
        let current = self
            .call(STATION_INDEX, NativeArgs::new())
            .map(|r| r.i32())
            .unwrap_or(0xFF);
        // Off (0xFF) or out of range: start from the first station.
        let index = if current < 0 || current >= count { 0 } else { current };
        // Walk past display-only shared-FM entries so cycling never tunes one.
        for offset in 1..=count {
            let next = (index + steps * offset).rem_euclid(count);
            let Some(hash) =
                self.call(STATION_NAME, NativeArgs::new().i32(next)).map(|r| r.u32())
            else {
                return false;
            };
            if !is_display_only(hash) {
                return self.tune(hash);
            }
        }
        false
    }

    /// The next station.
    pub fn next(&self) -> bool {
        self.cycle(1)
    }

    /// The previous station.
    pub fn previous(&self) -> bool {
        self.cycle(-1)
    }

    /// True when the game's own tuned-station readings say `station_hash`.
    fn tuned_to(&self, entity: (u64, u64), station_hash: u32) -> bool {
        let from_entity = self
            .call(ENTITY_TUNED_STATION, NativeArgs::new().handle(entity.0, entity.1))
            .map(|r| r.u32())
            .unwrap_or(0);
        let from_active = self
            .call(ENTITY_RADIO_STATION, NativeArgs::new().handle(entity.0, entity.1))
            .map(|r| r.u32())
            .unwrap_or(0);
        let from_player = self.call(STATION_HASH, NativeArgs::new()).map(|r| r.u32()).unwrap_or(0);
        from_entity == station_hash || from_active == station_hash || from_player == station_hash
    }

    /// Tunes the player's radio to `station_hash` (the playing entity's radio
    /// when in a vehicle). [`OFF_STATION`] turns it off. The game refuses a
    /// station change on an off radio, so the radio is turned on first; the
    /// tuned-station readings are a fallback when the native's BOOL says no.
    pub fn tune(&self, station_hash: u32) -> bool {
        if station_hash == 0 || is_display_only(station_hash) {
            return false;
        }
        if station_hash == OFF_STATION {
            return self.off();
        }
        self.tune_report(station_hash).taken()
    }

    /// The diagnostic form of [`Radio::tune`]: every native answer and both
    /// probes are kept so `vise.log` shows why a station switch was refused.
    pub fn tune_report(&self, station_hash: u32) -> TuneReport {
        let before = self.probe();
        let on_taken = self.on();
        let ped = self.player_ped();
        let Some(entity) = self.radio_entity() else {
            return TuneReport {
                hash: station_hash,
                before,
                on_taken,
                remove_override: None,
                attempts: Vec::new(),
                after: self.probe(),
            };
        };
        // VISE's vicehook radioStationTune clears any scripted radio override
        // on the entity before calling _CHANGE_ENTITY_RADIO_STATION; a leftover
        // override also explains a radio that turns on but will not retune.
        let remove_override = self
            .call(REMOVE_ENTITY_OVERRIDE, NativeArgs::new().handle(entity.0, entity.1))
            .map(|r| r.bool());
        let mut entities = vec![(
            entity,
            if ped == Some(entity) { "ped" } else { "vehicle" },
        )];
        if let Some(ped) = ped
            && ped != entity
        {
            entities.push((ped, "ped"));
        }
        let mut attempts = Vec::new();
        // VISE's own menu uses (true, false); vicehook uses (true, true).
        for (ent, role) in entities {
            for (p2, p3) in [(true, false), (true, true), (false, false)] {
                let answer = self
                    .call(
                        CHANGE_STATION,
                        NativeArgs::new()
                            .handle(ent.0, ent.1)
                            .u32(station_hash)
                            .bool(p2)
                            .bool(p3),
                    )
                    .map(|r| r.bool());
                let tuned = self.tuned_to(entity, station_hash);
                let hit = answer == Some(true) || tuned;
                attempts.push(TuneAttempt {
                    role,
                    p2,
                    p3,
                    answer,
                    tuned,
                });
                if hit {
                    break;
                }
            }
            if attempts.iter().any(|a| a.answer == Some(true) || a.tuned) {
                break;
            }
        }
        TuneReport {
            hash: station_hash,
            before,
            on_taken,
            remove_override,
            attempts,
            after: self.probe(),
        }
    }

    /// Turns the player's radio off (the vehicle's radio too when driving).
    pub fn off(&self) -> bool {
        let player = self.call(TURN_RADIO_OFF, NativeArgs::new().bool(true)).is_some();
        let mut vehicle = false;
        if let (Some(ped), Some(entity)) = (self.player_ped(), self.radio_entity())
            && entity != ped
        {
            vehicle = self
                .call(
                    TURN_ENTITY_RADIO_OFF,
                    NativeArgs::new().handle(entity.0, entity.1).bool(true),
                )
                .map(|r| r.bool())
                .unwrap_or(false);
        }
        player || vehicle
    }

    /// Turns the player's radio back on (the vehicle's radio too when
    /// driving). The station is whatever the game last had tuned. The reverse-
    /// engineered `forceOrImmediate` BOOL is tried with both values, checking
    /// the actual on state after each so a native that returns the previous
    /// state does not hide a successful turn-on.
    pub fn on(&self) -> bool {
        for arg in [true, false] {
            if self.call(TURN_RADIO_ON, NativeArgs::new().bool(arg)).is_some_and(|r| r.bool())
                || self.call(RADIO_IS_ON, NativeArgs::new()).is_some_and(|r| r.bool())
            {
                break;
            }
        }
        let mut vehicle = false;
        if let (Some(ped), Some(entity)) = (self.player_ped(), self.radio_entity())
            && entity != ped
        {
            for arg in [true, false] {
                if self
                    .call(
                        TURN_ENTITY_RADIO_ON,
                        NativeArgs::new().handle(entity.0, entity.1).bool(arg),
                    )
                    .is_some_and(|r| r.bool())
                    || self
                        .call(
                            ENTITY_RADIO_IS_ON,
                            NativeArgs::new().handle(entity.0, entity.1).bool(true),
                        )
                        .is_some_and(|r| r.bool())
                {
                    vehicle = true;
                    break;
                }
            }
        }
        self.call(RADIO_IS_ON, NativeArgs::new()).is_some_and(|r| r.bool())
            || vehicle
            || self.radio_entity().is_some_and(|e| {
                self.call(ENTITY_RADIO_IS_ON, NativeArgs::new().handle(e.0, e.1).bool(true))
                    .is_some_and(|r| r.bool())
            })
    }

    /// Skips 300 s into the current track (the game's own skip step).
    pub fn skip(&self) -> bool {
        self.call(SKIP_FORWARD, NativeArgs::new()).is_some()
    }

    /// Seeks the current track to `seconds` from its start.
    pub fn seek(&self, seconds: f32) -> bool {
        let station = self
            .call(STATION_HASH, NativeArgs::new())
            .map(|r| r.u32())
            .unwrap_or(0);
        if station == 0 || station == OFF_STATION {
            return false;
        }
        self.call(
            TRACK_SEEK,
            NativeArgs::new().u32(station).f32(seconds.max(0.0)),
        )
        .map(|r| r.bool())
        .unwrap_or(false)
    }
}

/// The JSON shape `radio` answers with.
pub fn state_json(state: &State) -> String {
    let mut map = BTreeMap::new();
    map.insert("ok".to_string(), Json::Bool(true));
    map.insert("on".to_string(), Json::Bool(state.on));
    map.insert("retuning".to_string(), Json::Bool(state.retuning));
    map.insert("custom".to_string(), Json::Bool(is_custom_station(state.station_hash)));
    map.insert("station".to_string(), Json::Number(f64::from(state.station_hash)));
    map.insert("track_key".to_string(), Json::Number(f64::from(state.track_key)));
    map.insert(
        "station_label".to_string(),
        Json::Str(station_label(state.station_hash)),
    );
    map.insert("song".to_string(), Json::Str(state.song.clone()));
    map.insert("artist".to_string(), Json::Str(state.artist.clone()));
    map.insert("position_ms".to_string(), Json::Number(state.position_ms as f64));
    map.insert("duration_ms".to_string(), Json::Number(state.duration_ms as f64));
    json::stringify(&Json::Object(map))
}

/// The JSON shape `stations` answers with.
pub fn stations_json(list: &[u32]) -> String {
    let stations: Vec<Json> = list
        .iter()
        .map(|hash| {
            let mut map = BTreeMap::new();
            map.insert("hash".to_string(), Json::Number(f64::from(*hash)));
            map.insert("label".to_string(), Json::Str(station_label(*hash)));
            map.insert("tunable".to_string(), Json::Bool(!is_display_only(*hash)));
            Json::Object(map)
        })
        .collect();
    let mut map = BTreeMap::new();
    map.insert("ok".to_string(), Json::Bool(true));
    map.insert("stations".to_string(), Json::Array(stations));
    json::stringify(&Json::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_off_station_has_the_documented_hash() {
        // joaat32("OFF"), binary-verified as the only hardcoded station id.
        assert_eq!(OFF_STATION, 0x077E9145);
    }

    #[test]
    fn the_custom_station_range_is_the_text_hook_pool() {
        assert!(is_custom_station(CUSTOM_STATION_FIRST));
        assert!(is_custom_station(CUSTOM_STATION_LAST));
        assert!(!is_custom_station(CUSTOM_STATION_FIRST - 1));
        assert!(!is_custom_station(CUSTOM_STATION_LAST + 1));
        assert!(!is_custom_station(OFF_STATION));
    }

    #[test]
    fn the_label_words_come_from_the_buffers_returned_length() {
        assert_eq!(label_bytes(b"Hello\0", 5), b"Hello");
        assert_eq!(label_bytes(b"", 5), b"");
        assert_eq!(label_bytes(b"Hi\0", 0), b"");
        assert_eq!(label_bytes(b"Hi\0", -1), b"");
        // A length past the buffer never reads past it.
        assert_eq!(label_bytes(b"Trunc", 100), b"Trunc");
        // A NUL inside the length cuts the words there.
        assert_eq!(label_bytes(b"ab\0cd", 5), b"ab");
    }

    #[test]
    fn game_markup_is_stripped_from_text() {
        assert_eq!(
            clean_text("~fo|FontName=$font7~Stran~s~ger~s~"),
            "Stranger"
        );
        assert_eq!(
            clean_text("~fo|FontName=$font7~STEPHEN STILLS~fo~"),
            "STEPHEN STILLS"
        );
        assert_eq!(
            clean_text("~HUD_COLOUR_WHITE~Hello~n~world~r~  \t\n "),
            "Hello world"
        );
        assert_eq!(clean_text("~~"), "");
        assert_eq!(clean_text("plain  text"), "plain text");
    }

    #[test]
    fn known_station_names_come_from_the_map() {
        assert_eq!(station_label(0xF399_2334), "AfroBank FM / 非洲流行电台");
        assert_eq!(station_label(0x5869_FB39), "The Chamber 106.6 / 步室106");
        assert_eq!(station_label(0xE3D4_F136), "CircoLoco Records Radio / CircoLoco Records 电台");
        assert_eq!(station_label(0xF208_2835), "Back Country Radio / 乡村民谣电台");
        assert_eq!(station_label(0xACBC_6409), "Worldwide FM / 全球FM");
        assert_eq!(station_label(OFF_STATION), "Radio Off");
        assert_eq!(station_label(0x1234_ABCD), "Station 1234ABCD");
    }

    #[test]
    fn the_shared_podcast_station_is_display_only() {
        // map.txt's ##点播 section marks the shared FM slot.
        assert_eq!(station_label(0x4854_8C26), "Podcast点播");
        assert!(is_display_only(0x4854_8C26));
        assert!(!is_display_only(0xF399_2334));
        assert!(!is_display_only(OFF_STATION));
        let text = stations_json(&[0xF399_2334, 0x4854_8C26]);
        assert!(text.contains(r#""tunable":true"#));
        assert!(text.contains(r#""tunable":false"#));
        assert!(text.contains("Podcast点播"));
    }

    #[test]
    fn force_on_reports_every_native_answer() {
        let result = ForceOn {
            before: Probe {
                in_vehicle: false,
                ..Probe::default()
            },
            after: Probe {
                local_radio_is_on: true,
                station_hash: 0xF399_2334,
                ..Probe::default()
            },
            player_turns: vec![(true, Some(false), false), (false, Some(true), true)],
            entity_turns: vec![(true, Some(true), true)],
        };
        assert!(result.taken());
        let line = force_on_log_line(&result);
        assert!(line.contains("ctx=foot"));
        assert!(line.contains("player[1(ans=0,on=0) 0(ans=1,on=1)]"));
        assert!(line.contains("taken=1"));
        assert!(probe_json(&result.after).contains(r#""context":"foot-radio""#));
    }

    #[test]
    fn a_state_updates_and_labels_itself() {
        let mut state = State {
            on: true,
            station_hash: 0x1234_ABCD,
            song: "Song".to_string(),
            artist: "Artist".to_string(),
            position_ms: 1_000,
            duration_ms: 200_000,
            ..State::default()
        };
        let update = state.update();
        assert_eq!(update.title, "Song");
        assert_eq!(update.artist, "Artist");
        assert_eq!(update.album, "Station 1234ABCD");
        assert_eq!(update.status, "playing");
        assert_eq!(update.app, APP);

        // A timeline-only change is not a track change.
        let mut moved = state.clone();
        moved.position_ms = 2_000;
        assert!(!moved.track_changed(&state));
        // A track change is.
        moved.song = "Next".to_string();
        assert!(moved.track_changed(&state));
        // A new sound hash is a track change even with the same texts.
        let mut keyed = state.clone();
        keyed.track_key = 0x1111;
        let mut rekeyed = keyed.clone();
        rekeyed.track_key = 0x2222;
        assert!(rekeyed.track_changed(&keyed));
        // A zero key (no sound hash) is not compared.
        keyed.track_key = 0;
        assert!(!keyed.track_changed(&State { track_key: 0x2222, ..keyed.clone() }));

        state.on = false;
        assert_eq!(state.update().status, "stopped");
    }

    #[test]
    fn the_json_shapes_carry_the_labels() {
        let text = state_json(&State {
            on: false,
            station_hash: OFF_STATION,
            ..State::default()
        });
        assert!(text.contains(r#""on":false"#));
        assert!(text.contains("Radio Off"));
        let text = stations_json(&[0x1234_ABCD, OFF_STATION]);
        assert!(text.contains("Station 1234ABCD"));
        assert!(text.contains("Radio Off"));
    }
}
