# Upgrading Shrike

## 2.3.0 -> 2.4.0 (in-place update, VISE 1.1.0 required)

2.4.0 keeps the same one-folder package layout, entry point and settings, but
**requires VISE 1.1.0 or newer**. The door module reads the game's own door
table with `vise.memory.read` (a few guarded reads a tick) instead of the
`VISE::_DOOR_*` natives, which are a guarded walk of all 1,250 doors and cost
3-10 ms per call. `vise.memory.read` does not exist in 1.0.x, so VISE older
than 1.1.0 is not supported: the log says `Shrike 2.4.0 needs VISE 1.1.0 or
newer (vise.memory.read is missing)` and door forcing stays off.

1. Update VISE to 1.1.0 or newer, then close the game.
2. Replace `packages/shrike/` with the new `shrike` folder: delete the old
   `packages/shrike/` first, or unzip over it.
3. Start the game. `vise.log` should show `loaded, version 2.4.0 (VISE
   1.1.0)` and `doors: reading the game door table directly (128 groups, 1250
   doors)`.

Saved settings carry over. 2.4.0 adds no new setting keys and no setting was
renamed or removed.

Rollback: restore the 2.3.0 `packages/shrike/` folder; 2.3.0 runs on VISE 1.0.0+.

## 2.2.0 -> 2.3.0 (in-place update, VISE 1.0.0 required)

2.3.0 keeps the same one-folder package layout, entry point and settings, but
**requires VISE 1.0.0 or newer** (no backward compatibility with 0.9.x): it
uses VISE 1.0.0's built-in natives `VISE::_LAW_*`, `VISE::_WEAPON_INFO_*` and
`VISE::_DOOR_*`.

1. Update VISE to 1.0.0 or newer, then close the game.
2. Replace `packages/shrike/` with the `shrike` folder from
   `Shrike-2.3.0.zip`: delete the old `packages/shrike/` first, or unzip over
   it.
3. Start the game. `vise.log` should contain `shrike: loaded, version 2.3.0`
   and the Shrike panel footer should read `v2.3.0`.

Saved settings carry over. One setting is added: `john_wick` (**John Wick
mode**, **Beta** tab, default **off**). No setting was renamed or removed. The
**Beta** tab now holds three rows: Coast Guard, Tank and John Wick mode.

| File | Change in 2.3.0 |
| --- | --- |
| `vise.mod.json` | `version` is now `2.3.0` |
| `scripts/lib/core.luau` | VISE 1.0.0 wrappers: `law_state` / `wanted_state` (real wanted level, score, pursuers), `weapon_heat_of` (group/carry-class classification for weapons missing from the table), `gps_route_length` (actual waypoint route length) and `navmesh_point` (closest ped-navmesh point); new setting `john_wick` (default off) |
| `scripts/main.luau` | wanted guard and wanted raises use the real law state (stars and pursuers) and retry a refused raise briefly; GPS route and navmesh waypoint anchoring; closer tactical drop-off and John Wick wanted auto-dispatch, evade countdown and native police cleanup |
| `scripts/lib/police.luau` | threat and armed checks use `weapon_heat_of`; wanted checks use `wanted_state`; John Wick director snapshot (wanted player counted as shooters/arms, no patrol replacements) and situational cover kept |
| `scripts/lib/dispatch.luau` | waypoint survey uses GPS route length and the navmesh anchor; off-level road nodes count as unreachable (officers go in on foot); `vise.spawn` police filters for John Wick mode |
| `scripts/lib/director.luau` | John Wick mode: no air/tank, no patrol replacements, double heavy waves every 3 s, +2 heavy target up to 8, 24 vans per scene, 14 ground slots, 6 s regroup; fleeing-suspects branch receives the John Wick flag |
| `scripts/lib/doors.luau` | rewritten on the VISE 1.0.0 door table (`_DOOR_SNAPSHOT` / `_DOOR_GET_POS` / `_DOOR_GET_INFO`), cached positions, doors unlocked/opened by id; no object scanning |
| `scripts/lib/phone_ui.luau` | John Wick mode row on the Beta tab; 911/Shrike tiles answer while a finished call screen is showing; per-action key debounce |

Behaviour changes:

- The calm watchdog reads the real wanted level and pursuer count from
  `CPedECS_C4A`, so it no longer pulls game police off while stars or pursuers
  are still active, even if `GET_PLAYER_WANTED_LEVEL` reads 0.
- Weapons not in Shrike's fixed table (modded or new weapons) are classified by
  their game weapon group (`GROUP_RIFLE`, `GROUP_PISTOL`, ...) and carry class
  instead of defaulting to a plain gun.
- Door handling uses the game's door table once (about 1,250 doors, cached
  positions) instead of scanning nearby objects with itemsets; the first
  snapshot can still hitch for a moment (0.1-0.8 s observed), and doors that
  are not streamed in are retried on the next request.
- Waypoint dispatch reads the actual GPS route length and the closest
  ped-navmesh point; when the route is much longer than the straight line or
  the nearest road node is on another level (an overpass), the car parks at the
  road node and the crew walks in (or goes in on foot at the navmesh point).
- John Wick mode (BETA, off by default) is experimental: native game police are
  suppressed by active removal within 100 m of a wanted player (their cars are
  taken with them, empty native police cars are swept, Shrike's own units are
  excluded), so the log shows `john wick mode: removed ...` lines and short
  hitches can occur; Bystander 911 is suppressed within 300 m of an active
  Shrike police scene by design.

Rollback: restore the 2.2.0 `packages/shrike/` folder; 2.2.0 runs on VISE
0.9.x and 1.0.0 and ignores the saved `setting_john_wick` entry.

## 2.1.0 -> 2.2.0 (in-place update)

2.2.0 keeps the same one-folder package layout, entry point and requirements
as 2.1.0 (VISE 0.9.x; GTA VI 1.0.2.1). There are no file
moves and no removed or renamed settings.

### Steps

1. Close the game.
2. Replace `packages/shrike/` with the `shrike` folder from
   `Shrike-2.2.0.zip`: delete the old `packages/shrike/` first, or unzip over
   it. Do not leave files from both versions mixed in the folder.
3. Start the game. `vise.log` should contain `shrike: loaded, version 2.2.0`
   and the Shrike panel footer should read `v2.2.0`.
4. Open the **Shrike** app: Settings is now paged (6 rows a page, `PAGE 1/2`);
   the new **Bystander 911** and **Crash exempt** rows are in the list, and the
   **Tank** row moved to the **Beta** tab (next to Coast Guard).

### What changed in the package

| Path | Change |
|---|---|
| `vise.mod.json` | `version` is now `2.2.0` |
| `scripts/lib/core.luau` | new settings `bystander_reports` and `player_crash_exempt` (both default on); version fallback now read from generated `about.luau` |
| `scripts/lib/police.luau` | `bystander_reports` gate on bystander reports; bystander suspect attribution (`crash_suspect`, `player_caused_crash`), `wanted_poll` arrest flow, wanted leads followed but not shot by air/boat |
| `scripts/lib/dispatch.luau` | `M.mark_suspect`, `M.call_police` returns the unit, `water_z` forward declaration (fixes a 911 call crash) |
| `scripts/lib/phone_ui.luau` | paged Settings page (6 rows a page, detail box, pinned Reset/About), Bystander 911 and Crash exempt rows, Tank moved to the Beta tab |
| `scripts/main.luau` | redeploy clears pursuit/hold and route log flags of the old scene |

### Settings

Saved settings from 2.1.0 are kept as they are (`vise.storage`). Two options
are added:

| Key | 2.1.0 | 2.2.0 |
|---|---|---|
| `bystander_reports` | no | yes (Settings page: Bystander 911, default on) |
| `player_crash_exempt` | no | yes (Settings page: Crash exempt, default on) |

No setting was renamed or removed. The **Tank** switch moved from Settings to
the **Beta** tab (same key `tank_support`, still off by default). **Reset all
settings** now also resets `bystander_reports` and `player_crash_exempt`.

### Behaviour changes to expect

- A bad crash reported by a passer-by now names the other driver as a suspect
  when there is evidence (that vehicle damaged the victim, or it was moving
  fast), and a carjacking names the driver who took the car. Officers try to
  arrest them (drive after their car, order a stopped driver out, run them down
  on foot); the suspect is never the player. If the suspect turns hostile they
  become a normal threat.
- With `bystander_reports` on (default), passers-by keep calling 911 near you
  for burning cars, carjackings, bad crashes, armed strangers and brawls, so
  units can turn up without you calling. Turn **Bystander 911** off to stop all
  of them; calls you make and the response director still work.
- With `player_crash_exempt` on (default), a crash caused by the player's own
  vehicle is skipped entirely (no bystander report, no police or EMS). Turn it
  off if you want bystanders to report your crashes too.
- The Settings page is paged: 6 rows per page, a `PAGE x/y` counter, the
  selected row's detail in its own box, and Reset/About pinned below.
- A crew redeploying to another scene starts clean (no leftover pursuit
  exemption or route log flags from the old scene).

### Rollback to 2.1.0

1. Close the game.
2. Delete `packages/shrike/`.
3. Extract `Shrike-2.1.0.zip` so `packages/shrike/vise.mod.json` exists again,
   and start the game. Saved settings still apply; the
   `setting_bystander_reports` and `setting_player_crash_exempt` entries in VISE
   storage are simply ignored by 2.1.0, and the tank is back in Settings.

## 2.0.0 -> 2.1.0 (in-place update)

2.1.0 keeps the same one-folder package layout, entry point and requirements
as 2.0.0 (VISE 0.9.x; GTA VI 1.0.2.1). There are no file
moves and no removed or renamed settings.

### Steps

1. Close the game.
2. Replace `packages/shrike/` with the `shrike` folder from
   `Shrike-2.1.0.zip`: delete the old `packages/shrike/` first, or unzip over
   it. Do not leave files from both versions mixed in the folder.
3. Start the game. VISE reloads the package; `vise.log` should contain
   `shrike: loaded, version 2.1.0` and the Shrike panel footer should read
   `v2.1.0` (the version now comes from `vise.mod.json`).
4. Open the **Shrike** app: the panel now has three tabs (`STATUS`,
   `SETTINGS`, `BETA`); Settings has `Reset all settings` and `About Shrike`
   at the bottom; the new `coast_guard` switch is on the BETA tab.

### What is new in the package

| Path | Change |
|---|---|
| `scripts/lib/director.luau` | new: response director (waves, vehicle pool, air/tank timing, regroup after a wipe) |
| `scripts/lib/about.luau` | new: generated About page data (do not edit by hand) |
| `vise.mod.json` | new custom `meta` block (author, license, source, upstream, tagline, note); `version` is now `2.1.0` and is read at runtime |
| `scripts/lib/core.luau` | new setting `coast_guard` (default on, BETA); version read from `vise.mod.version` |
| `scripts/lib/phone_ui.luau` | three tabs, scene switcher, unit paging, About page, version line |
| `tools/sync_about.py` | regenerates `about.luau` from `vise.mod.json` `meta` (`--check` verifies) |

### Settings

Saved settings from 2.0.0 are kept as they are (`vise.storage`). One option is
added:

| Key | 2.0.0 | 2.1.0 |
|---|---|---|
| `coast_guard` | no | yes (BETA tab, default on) |

No setting was renamed or removed. **Reset all settings** now also resets
`coast_guard`. `tank_support` is still off by default.

### Behaviour changes to expect

- Scenes in different areas are now separate incidents with their own lead,
  escalation pool, director and panel page; the Status page shows one scene at
  a time (`LEFT`/`RIGHT` switches scenes, `UP`/`DOWN` pages the unit list).
- Escalation is driven by the director instead of fixed heat thresholds; the
  panel shows its tier as five blocks (`PATROL` ... `ALL IN`) instead of a heat
  number.
- A crew whose scene is cleared can redeploy to help another scene that still
  has a live fight.
- Coast Guard boats are BETA: a 911 call from the water or a water waypoint
  sends a boat; turn `coast_guard` off on the BETA tab to fall back to a
  patrol car (water waypoints are then refused).
- If you change the About page data, edit `vise.mod.json` `meta` and run
  `python tools/sync_about.py`; do not edit `scripts/lib/about.luau` by hand.

### Rollback to 2.0.0

1. Close the game.
2. Delete `packages/shrike/`.
3. Extract `Shrike-2.0.0.zip` so `packages/shrike/vise.mod.json` exists again,
   and start the game. Saved settings still apply; the `setting_coast_guard`
   entry in VISE storage is simply ignored by 2.0.0.

## 1.0.0 -> 2.0.0 (flat scripts -> one-folder package)

2.0.0 moves Shrike from two loose items in `scripts/` to a VISE one-folder
package under `packages/` and splits the single script into modules. The old
flat files are not read any more, so leaving them in place loads a second,
older copy of the mod.

### What moved

| 1.0.0 | 2.0.0 |
|---|---|
| `scripts/shrike.luau` (settings at the top, single script) | `packages/shrike/vise.mod.json` + `packages/shrike/scripts/main.luau` + `packages/shrike/scripts/lib/*.luau` |
| `scripts/shrike/icon911.png` | `packages/shrike/assets/icon-shrike.png` |
| `scripts/shrike/*.opus` | `packages/shrike/assets/*.opus` |
| (none) | `packages/shrike/assets/bg-shrike.jpg` |
| (settings edited in `scripts/shrike.luau`) | `packages/shrike/scripts/lib/core.luau` (`SETTINGS`) or the Shrike app's Settings page |

Package root must contain `vise.mod.json`:

```text
<VISE>/
  packages/
    shrike/
      vise.mod.json
      scripts/
        main.luau
        lib/*.luau
      assets/
        *.opus
        bg-shrike.jpg
        icon-shrike.png
```

### Requirements

- VISE **v1.0.0 or newer** is required since 2.3.0 (VISE 1.0.0 built-in
  natives). 2.0.0-2.2.0 required VISE 0.9.1+ for `packages/` discovery and
  were developed on v0.9.10; 2.0.0 will not load on VISE 0.9.0.
- GTA VI **1.0.2.1** on PC.

### Steps

1. Update VISE to v1.0.0 or newer.
2. Close the game.
3. Delete the 1.0.0 flat install from the VISE `scripts` folder:
   - `scripts/shrike.luau`
   - `scripts/shrike/` (icons and opus files)
   - Also remove a leftover Help Me! install if present:
     `scripts/helpme.luau` and `scripts/helpme/`.
4. Extract `Shrike-2.0.0.zip` into the VISE root so that
   `packages/shrike/vise.mod.json` exists. Do not extract into `scripts/`.
   If the archive contains an outer `shrike/` folder, that folder belongs
   directly inside `packages/`.
5. Start the game. VISE discovers packages at startup (`packages/<id>/`).
6. Check the phone: the **911** tile and the **Shrike** app should both be on
   the home screen, and `vise.log` should contain
   `shrike: loaded, version 2.0.0`.
   Note: the 1.0.0 script also logged version `2.0.0`, so use the Shrike app
   and the `packages/shrike/` folder to confirm the new build is the one
   running.

### Settings

Settings are not imported from 1.0.0. If you edited `SETTINGS` in the old
`scripts/shrike.luau`, re-apply your values in
`packages/shrike/scripts/lib/core.luau` or toggle them on the Shrike app's
**Settings** page (saved with `vise.storage`; a saved value wins over the file
default until **Reset all settings**).

| Key | 1.0.0 | 2.0.0 |
|---|---|---|
| `medics_kneel` | yes | yes |
| `firefighters_hose` | yes | yes |
| `firetruck_cannon` | yes | yes |
| `tow_truck` | yes | yes |
| `tow_fixed_fallback` | yes | yes |
| `auto_ambulance` | no | yes (default on) |
| `auto_fire_department` | no | yes (default on) |
| `wanted_punishment` | no | yes (default on) |
| `tank_support` | no | yes (default **off**) |
| `k9_support` | no | yes (default on) |
| `distraction_assault` | no | yes (default on) |

`native_dispatch` from the 1.0.x line is gone: all Shrike units are Lua units
now; the game's own LAW dispatch is never used for 911 calls.

The log prefix stays `shrike:` and the test export stays `vise.exports`
`shrike.test`.

### Rollback to 1.0.0

1. Close the game.
2. Delete `packages/shrike/`.
3. Extract `Shrike-1.0.0.zip` into the VISE `scripts` folder so
   `scripts/shrike.luau` and `scripts/shrike/` sit side by side.
4. Do not keep both layouts installed at the same time.

### Troubleshooting

| Symptom | Cause / fix |
|---|---|
| Package not loaded | `vise.mod.json` is not at the package root (for example nested one folder too deep), or VISE is older than 1.0.0 (2.3.0 requires VISE 1.0.0+). Check `vise.log`. |
| Two 911 tiles or duplicate units | Old `scripts/shrike.luau` and/or `scripts/shrike/` still present. Remove them and restart. |
| File edit to `core.luau` has no effect | A value saved from the Shrike Settings page overrides the file default. Use **Reset all settings** in the app, or delete the `setting_*` entries from VISE storage. |
| Call screen missing | The held phone entity was not found; calls still work by sound (existing limitation). |
| Coast Guard boat does not move or misbehaves | BETA feature: switch `Coast Guard` off on the **BETA** tab. Check `vise.log` for `boat mission did not move the boat, driving it with the vehicle task instead` to see whether the fallback task took over. |
| About page shows stale data | Edit `vise.mod.json` `meta`, run `python tools/sync_about.py`, then copy the updated `about.luau` into `packages/shrike/scripts/lib/`. |
| Your own crashes are not reported | `Crash exempt` (`player_crash_exempt`) is on by default. Turn it off in Settings to let bystanders report your crashes; the player is never named as a suspect either way. |
| A bystander crash sent police but no arrest | The other driver is only named when there is evidence (that vehicle damaged the victim, or it was moving fast). With no evidence the crew searches and secures like before. Check `vise.log` for `the other driver is the suspect`. |
| John Wick mode still shows native cops or log spam | BETA limitation: the game's dispatch does not use the hooked spawn paths, so native officers/cars within 100 m of a wanted player are removed actively (`john wick mode: removed ...`, throttled to 15 s / 30 s). Turn `John Wick mode` off on the **BETA** tab to return to the game's own wanted response. |
| First door interaction hitches for a moment | The door table (about 1,250 doors) is snapshotted once per session; later requests use the cache. |

### Uninstall

Delete `packages/shrike/`, or move it to `packages/.disabled/shrike/`.
