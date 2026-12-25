# Upgrading Shrike

## 2.1.0 -> 2.2.0 (in-place update)

2.2.0 keeps the same one-folder package layout, entry point and requirements
as 2.1.0 (VISE v0.9.1+, tested on v0.9.10; GTA VI 1.0.2.1). There are no file
moves and no removed or renamed settings.

### Steps

1. Close the game.
2. Replace `packages/shrike/` with the `shrike` folder from
   `Shrike-2.2.0.zip`: delete the old `packages/shrike/` first, or unzip over
   it. Do not leave files from both versions mixed in the folder.
3. Start the game. `vise.log` should contain `shrike: loaded, version 2.2.0`
   and the Shrike panel footer should read `v2.2.0`.
4. Open the **Shrike** app: Settings is now paged (6 rows a page, `PAGE 1/2`);
   the new **Crash exempt** row is on the first page.

### What changed in the package

| Path | Change |
|---|---|
| `vise.mod.json` | `version` is now `2.2.0` |
| `scripts/lib/core.luau` | new setting `player_crash_exempt` (default on); version fallback now read from generated `about.luau` |
| `scripts/lib/police.luau` | bystander suspect attribution (`crash_suspect`, `player_caused_crash`), `wanted_poll` arrest flow, wanted leads followed but not shot by air/boat |
| `scripts/lib/dispatch.luau` | `M.mark_suspect`, `M.call_police` returns the unit, `water_z` forward declaration (fixes a 911 call crash) |
| `scripts/lib/phone_ui.luau` | paged Settings page (6 rows a page, detail box, pinned Reset/About), Crash exempt row |
| `scripts/main.luau` | redeploy clears pursuit/hold and route log flags of the old scene |

### Settings

Saved settings from 2.1.0 are kept as they are (`vise.storage`). One option is
added:

| Key | 2.1.0 | 2.2.0 |
|---|---|---|
| `player_crash_exempt` | no | yes (Settings page, default on) |

No setting was renamed or removed. **Reset all settings** now also resets
`player_crash_exempt`.

### Behaviour changes to expect

- A bad crash reported by a passer-by now names the other driver as a suspect
  when there is evidence (that vehicle damaged the victim, or it was moving
  fast), and a carjacking names the driver who took the car. Officers try to
  arrest them (drive after their car, order a stopped driver out, run them down
  on foot); the suspect is never the player. If the suspect turns hostile they
  become a normal threat.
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
   `setting_player_crash_exempt` entry in VISE storage is simply ignored by
   2.1.0.

## 2.0.0 -> 2.1.0 (in-place update)

2.1.0 keeps the same one-folder package layout, entry point and requirements
as 2.0.0 (VISE v0.9.1+, tested on v0.9.10; GTA VI 1.0.2.1). There are no file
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

- VISE **v0.9.1 or newer** is required for `packages/` discovery (introduced
  in VISE 0.9.1). Developed and tested on **v0.9.10**. 2.0.0 will not load on
  VISE 0.9.0.
- GTA VI **1.0.2.1** on PC.

### Steps

1. Update VISE to v0.9.1 or newer (v0.9.10 recommended).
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
| Package not loaded | `vise.mod.json` is not at the package root (for example nested one folder too deep), or VISE is older than 0.9.1. Check `vise.log`. |
| Two 911 tiles or duplicate units | Old `scripts/shrike.luau` and/or `scripts/shrike/` still present. Remove them and restart. |
| File edit to `core.luau` has no effect | A value saved from the Shrike Settings page overrides the file default. Use **Reset all settings** in the app, or delete the `setting_*` entries from VISE storage. |
| Call screen missing | The held phone entity was not found; calls still work by sound (existing limitation). |
| Coast Guard boat does not move or misbehaves | BETA feature: switch `Coast Guard` off on the **BETA** tab. Check `vise.log` for `boat mission did not move the boat, driving it with the vehicle task instead` to see whether the fallback task took over. |
| About page shows stale data | Edit `vise.mod.json` `meta`, run `python tools/sync_about.py`, then copy the updated `about.luau` into `packages/shrike/scripts/lib/`. |
| Your own crashes are not reported | `Crash exempt` (`player_crash_exempt`) is on by default. Turn it off in Settings to let bystanders report your crashes; the player is never named as a suspect either way. |
| A bystander crash sent police but no arrest | The other driver is only named when there is evidence (that vehicle damaged the victim, or it was moving fast). With no evidence the crew searches and secures like before. Check `vise.log` for `the other driver is the suspect`. |

### Uninstall

Delete `packages/shrike/`, or move it to `packages/.disabled/shrike/`.
