<p align="center">
  <img src=".github/shrike-title.svg" alt="Shrike — 911 Emergency Response Overhaul" width="100%">
</p>

<p align="center">
  <strong>Shrike — 911 Emergency Response Overhaul for GTA VI</strong><br>
  Call 911 from your phone. Police, fire and EMS respond with lights, sirens and a response director.
</p>

<p align="center">
  <img alt="Fork of Help Me!" src="https://img.shields.io/badge/fork%20of-Help%20Me!-555?style=flat-square">
  <img alt="GTA VI 1.0.2.1" src="https://img.shields.io/badge/GTA%20VI-1.0.2.1-E81B2C?style=flat-square">
  <img alt="VISE 1.1.0+" src="https://img.shields.io/badge/VISE-1.1.0%2B-2160F0?style=flat-square">
  <img alt="Luau package" src="https://img.shields.io/badge/Luau-package-2b3240?style=flat-square">
  <img alt="Pre-release" src="https://img.shields.io/badge/status-pre--release-f5a80f?style=flat-square">
  <img alt="License: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-2b3240?style=flat-square">
  <img alt="GitHub stars" src="https://img.shields.io/github/stars/chencu5958/Shrike?style=flat-square&color=f5a80f">
</p>

**Shrike** is a Luau one-folder package for [VISE](https://github.com/letilav0/VISE) that turns GTA VI's phone into a working 911 line: pick **Police**, **Fire** or **Ambulance**, and a unit from the area drives to you, gets out and deals with what is happening. A second phone app, **Shrike**, shows the live scene, the response tier and the settings.

Shrike is an independent fork of [Help Me! by keiranross](https://github.com/keiranross/HelpMe) (GPL-3.0), heavily reworked for faster dispatch, per-scene incidents, a response director, waypoint operations, suspect pursuit, bystander reports, Coast Guard boats (BETA) and John Wick mode (BETA). It does not track the upstream project.

## 🚧 Status

> **2.4.0 - Alpha** — a large police, driving, door and weapon overhaul on the 2.x Lua line. The core 911 response, scenes, director and VISE 1.1.0 integrations are tested; the **Beta** tab options (Coast Guard, Tank and John Wick mode) are experimental and may still change.
>
> **Requires GTA VI 1.0.2.1 and VISE 1.1.0+.** 2.4.0 reads the game's door table through `vise.memory.read`, so VISE older than 1.1.0 is not supported.

## ✨ Features

- 📞 **911 call screen** — Police, Fire, Ambulance or hang up; the operator answers, and the line under **911** shows the unit's status (on the way, on scene, leaving).
- 📱 **Shrike panel** — Status (scene switcher, five-block response tier, shooter count, paged unit list, dispatch card), paged Settings, Beta tab and About page.
- 🎬 **Scenes and response director** — 911 calls and waypoint scenes in different areas run side by side with their own lead, escalation pool and director. The director sizes patrol cars, SWAT/NOOSE vans, helicopters and the optional tank from live shooters, weapons and casualties, regroups after a wipe and tracks fleeing suspects. Quiet crews divert to a nearby fight (mutual aid), crews join fights within reach of another scene, and a scene beyond 500 m is handed back to the game.
- 🗺️ **Waypoint operations** — send police to a map waypoint instead of yourself; reachability survey picks a car, on-foot officers or a Coast Guard boat; long drives use the game's own navmesh driving, and officers search enterable buildings (door-table spots included) and can sweep the area in assault mode.
- 🚔 **Suspect pursuit and wanted** — officers chase on foot, by car, helicopter and boat; wanted stars for attacking 911 officers or medics/firefighters, read through VISE law introspection; bystander crashes and carjackings identify the other driver as the suspect for arrest.
- 🎯 **Role-based loadouts** — patrol carries pistols/SMGs/shotguns, SWAT rifles/SMG/marksman rifles, NOOSE adds belt-fed LMGs; officers are armed at spawn and re-armed if they lose their weapon.
- 👥 **Bystander 911** — passers-by report burning cars, carjackings, bad crashes, armed strangers and brawls near you; **Crash exempt** keeps your own crashes out of it.
- 🚒 **Fire, EMS and Tow Truck** — hoses and water cannon, kneeling medics, automatic ambulance/fire support on police calls, and a Tow Truck contact.
- 🔫 **John Wick mode (BETA)** — infantry-only CQB: no air or tank, no patrol replacements, double SWAT/NOOSE waves every 3 s, closer tactical drop-off, automatic dispatch on wanted stars, native police suppression and a 20 s evade countdown that clears the wanted level.
- 🚤 **Coast Guard boats (BETA)** — water calls and water waypoints, boat patrols and firing, dry-shore landing.

## 📦 Install

**Requirements:** GTA VI **1.0.2.1** on PC and [VISE](https://github.com/letilav0/VISE) **1.1.0 or newer** (2.4.0 uses `vise.memory.read` for the door table). VISE older than 1.1.0 is not supported.

1. Install VISE 1.1.0+ into your game folder (follow VISE's README).
2. Download `Shrike-2.4.0.zip` from the releases page.
3. Unzip it into the VISE root so the file `packages/shrike/vise.mod.json` exists:
   ```
   <VISE>/
     packages/
       shrike/
         vise.mod.json
         scripts/
         assets/
   ```
4. Start the game. VISE loads the package at startup; the **911** and **Shrike** tiles appear on your phone's home screen, and **911** / **Tow Truck** appear in Contacts.

To uninstall, delete `packages/shrike/` (or move it to `packages/.disabled/shrike/`).

## ⬆️ Upgrading

**From an earlier version:**

1. Update VISE to 1.1.0 or newer, then close the game.
2. Delete the old `packages/shrike/` folder.
3. Unzip `Shrike-2.4.0.zip` into the VISE root so `packages/shrike/vise.mod.json` exists.
4. Start the game; `vise.log` should show `shrike: loaded, version 2.4.0` and the Shrike panel footer should read `v2.4.0`.

Saved settings carry over. 2.4.0 adds no new setting keys; it requires VISE 1.1.0+ for the door table (older VISE is not supported). Settings added since 2.2.0: `john_wick` (**John Wick mode**, Beta tab, off by default); since 2.1.0: `bystander_reports` (**Bystander 911**) and `player_crash_exempt` (**Crash exempt**), both on by default; since 2.0.0: `coast_guard` (**Coast Guard**, Beta tab, on by default). The Beta tab holds Coast Guard, Tank and John Wick mode, and Settings is paged (6 rows a page). **Reset all settings** also resets the Beta options.

**From 1.0.0 or Help Me!:** those versions used loose files under `scripts/`, so delete `scripts/shrike.luau`, `scripts/shrike/`, `scripts/helpme.luau` and `scripts/helpme/` first (leaving them loads a second copy), then follow the steps above. Settings from 1.0.0 are not migrated: re-apply them in the **Settings** page or in `packages/shrike/scripts/lib/core.luau`.

Full path map, settings table, rollback and troubleshooting: [UPGRADING.md](UPGRADING.md).

## 🎮 Using Shrike

### 📞 911 calls

Open the **911** app (or the **911** contact), then choose **Police**, **Fire** or **Ambulance** on the call screen. The unit sets off at once from a road out of sight and drives to you Code 3. Spawn distance scales with the area: about 80 m in the city, 110 m in towns, 140 m in the countryside. The same service can be called again 60 s after the last call, even while the first unit is still out.

### 🗺️ Waypoint dispatch

**Enter / A** on the **STATUS** page sends police to you; while a map waypoint is set it first opens a target picker (**Your location** or **Map waypoint**, shown with distance and direction). A waypoint scene is anchored to the waypoint, so walking away does not pull the officers off it. With **Waypoint assault** on (default), the crew gets out with weapons drawn and sweeps the area; with it off, they search and only fight armed or hostile people. Long drives are handed to the game's own navmesh driving (`TASK_VEHICLE_GOTO_NAVMESH`), with the road-node relay as fallback; the crew drives to the nearest reachable road and walks in, and the last few metres are taken at walking pace (at most 25 m at 8 m/s). If the waypoint is off the road network or on another level (an overpass), they spawn on foot at the navmesh point. A waypoint on water is served by Coast Guard when that Beta switch is on.

### 🚚 Tow truck

Call the **Tow Truck** contact. The truck comes for the car you last drove (or the nearest wreck), hooks it up and takes it to the impound lot; get out first, the truck waits a minute. If the game's tow hook refuses the car, it is carried fixed behind the truck.

### 🎮 Controls

- **Left / Right**: switch scenes on Status and tabs on other pages.
- **Up / Down**: page the unit list or Settings list, or move the selection.
- **Enter / A**: dispatch, toggle, or open About.
- **R / B**: close the panel or return from About.

Both the panel and the 911 call screen use `packages/shrike/assets/bg-shrike.jpg` (or `.png`) as their background; replace that file to change it (portrait, up to 2048 px a side). Without it the plain dark panel is used.

## 🧠 Response system

### 🎬 Scenes and the response director

Every call is a **scene**: a 911 call to you or a waypoint operation at a fixed map point. Scenes in different areas run side by side with their own lead, escalation pool, threat lists and director. Status shows one scene at a time (`1/2 YOU`, `2/2 WP 240 m NE`); when a scene is cleared, its police crew redeploys to help another active scene. A scene more than 500 m from the player (`active_m`) is handed back to the game, and a quiet crew can divert to a nearby fight (mutual aid) or join a fight another scene is running within reach.

The director reads live shooters, their weapons, hurt or down officers and medics/firefighters, plus the old heat value into a smoothed pressure, then decides:

- patrol cars: at least 2, one per 2 shooters, up to 8, replacements 20 s apart;
- heavy vans (SWAT/NOOSE): 3+ shooters or SWAT pressure, one per 6 shooters, up to 6 at once and 16 per scene (24 in John Wick mode); NOOSE for big or rifle-heavy groups;
- helicopters: one per 10 shooters, up to 3, only after a heavy wave;
- tank (if enabled): only at the highest pressure after a heavy wave;
- ground vehicles per scene: at most 12 (14 in John Wick mode).

After a wipe the next wave is held 18 s to regroup (6 s in John Wick mode). If suspects flee, the director keeps a helicopter or patrol car on them. The Status page shows the tier as `QUIET`, `PATROL`, `BACKUP`, `SWAT`, `NOOSE` or `ALL IN`.

### 🚑 Who comes

- **Police** — the area's own cars and uniforms. They fight anyone attacking you or them, never come after you unless you are wanted and attacking them, and otherwise search the area (including enterable buildings). Officers are armed with role-based loadouts and re-armed if disarmed; they pick the nearest visible threat nobody else has taken, advance within 30 m / under fire / when the target is indoors (cover is off in 2.4 so they push instead of holding behind the car), and a crew of three or more keeps one officer searching while the others fight. If the lead unit is wiped out, the next police unit on scene takes over. An ambulance is called automatically when officers are hurt or down; the fire department comes when something nearby is burning (both switchable in Settings).
- **Pursuit and wanted** — officers chase fleeing suspects with line of sight or a fresh last-known spot, on foot, by car, helicopter or boat. While you are wanted and attacking officers, they keep chasing (70 m chase, 75 m engage) and stand down when the wanted level clears. Hurt or dead medics and firefighters count as heavy pressure and raise wanted stars like attacking officers.
- **Bystander reports** — with **Bystander 911** on, passers-by report burning cars, carjackings, bad crashes, armed strangers or a brawl. For bad crashes and carjackings the other driver/carjacker is named as the suspect and officers move in to arrest them. **Crash exempt** keeps your own crashes out of the report.
- **K9** — SWAT/NOOSE units are joined by a scripted dog that follows its handler and charges live threats; boats never carry one.
- **Fire and EMS** — firefighters hose fires around you; EMTs treat you first, then officers and civilians (armed suspects skipped). While shots are still fired or police fight within 50 m, EMS stages outside (up to ~105 m) and moves in once it is safe or after 120 s.

Fire and EMS leave after a short while if there is nothing to do; police search for about a minute first. Everyone leaves when it is quiet, when you go far away (a scene beyond the 500 m active range is released back to the game), or after four minutes.

### 🔫 John Wick mode (BETA)

Experimental infantry-only CQB option on the **Beta** tab (`john_wick`, off by default).

- No air support or tank, no patrol replacements: ground slots go to SWAT/NOOSE. Heavy waves every 3 s, up to two vans at a time (target +2, up to 8 at once, 24 vans per scene, 14 ground vehicles), regroup 6 s after a wipe.
- Tactical vans stop 24 m from the player (patrol 30 m) instead of 50-55 m; in 2.4 combat cover is off for the crew, so they push and shoot instead of holding cover (advance flag within 30 m, under fire, or target indoors).
- Wanted stars without calling 911 make Shrike dispatch a police scene on the player automatically; each star counts as an extra shooter, scaling patrol -> SWAT -> NOOSE. Breaking contact (over 140 m from every live officer, no line of sight) starts a 20 s evade countdown (`EVADING (N s)` on Status) that clears the wanted level and withdraws the units.
- Native game police are suppressed while a Shrike police scene runs: `vise.spawn` filters reject hooked police spawns, and native officers or police cars that still appear within 100 m of a wanted player are removed (car taken too, empty native police cars swept, Shrike's own units excluded).
- Known limits: the game's own dispatch does not go through the hooked spawn paths, so suppression is active removal — expect `john wick mode: removed ...` log lines (throttled to 15 s, or 30 s for empty cars only). The sweep still scans 100 m around the player, but scans are cached per tick and the per-unit work is spread over 0.125 s slots instead of landing as one 30-50 ms spike; a very heavy scene can still cost a few ms a tick. SWAT/NOOSE arrival can take 20-50 s (spawn distance and traffic), and the breather after wiping a wave is roughly 15-30 s. Bystander 911 is suppressed within 300 m of an active Shrike police scene by design.

### 🚤 Coast Guard (BETA)

`coast_guard` on the **Beta** tab (on by default). A 911 police call made in or beside water, or a waypoint on water or an island, sends a Coast Guard boat with two officers. The boat spawns 25-260 m out, patrols the anchor and fires at hostiles within 45 m, and puts the crew ashore on dry ground only; no K9 on boats. With the switch off, a water 911 call falls back to a patrol car and a water waypoint is refused. The boat uses `TASK_BOAT_MISSION` (type 4) with a fallback to `TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT`.

## ⚙️ Settings

Defaults live in the `SETTINGS` block at the top of `packages/shrike/scripts/lib/core.luau`; edit and save to reload the package. The **Shrike** app's **Settings** page toggles the same options at runtime and saves them (`vise.storage`); a saved value wins until **Reset all settings** (which also resets the Beta options). Experimental options live on the **Beta** tab.

| Option | UI label | Default | What it does |
| --- | --- | --- | --- |
| `medics_kneel` | Medic kneel | on | Medics kneel by the people they treat. |
| `firefighters_hose` | Fire hose | on | Firefighters walk up and hose each fire (`false`: fires go out once they arrive). |
| `firetruck_cannon` | Water cannon | on | The engine driver stays in the truck and aims its water cannon while the partner hoses. |
| `tow_truck` | Tow contact | on | Adds the **Tow Truck** contact. |
| `tow_fixed_fallback` | Fixed tow | on | Car is carried fixed behind the truck, and when the hook refuses it. |
| `bystander_reports` | Bystander 911 | on | Passers-by report burning cars, carjackings, bad crashes, armed strangers and brawls near you. |
| `auto_ambulance` | Auto EMS | on | Automatically sends an ambulance when an officer on a police call is hurt or down. |
| `auto_fire_department` | Auto fire | on | Automatically sends the fire department when something near a police call burns. |
| `wanted_punishment` | Wanted stars | on | Wanted stars for ramming, punching or shooting 911 officers, or hurting medics/firefighters. |
| `tank_support` | Tank (Beta) | off | Allows the tank as a last resort at the highest director pressure. |
| `k9_support` | K9 unit | on | SWAT/NOOSE units are joined by a scripted police dog. |
| `distraction_assault` | Waypoint assault | on | Waypoint police sweep the area hot instead of only searching. |
| `player_crash_exempt` | Crash exempt | on | A bad crash caused by your own vehicle is not reported by bystanders. |
| `coast_guard` | Coast Guard (Beta) | on | Coast Guard boats for water calls and water waypoints. |
| `john_wick` | John Wick mode (Beta) | off | Infantry-only CQB mode with automatic wanted dispatch and evade countdown. |

## ⚠️ Notes and limits

- **Shrike never deletes ambient world vehicles** (deleting them crashes the game); its own car and crew are released back to the game when a unit finishes or a scene goes out of range, instead of being deleted (a wiped crew's car and bodies stay as world props). A stuck unit gets out and walks; a car only counts as on scene at the scene's own height (no stopping on an overpass above the scene), and a scene more than 500 m from the player is handed back to the game.
- **Pathing** uses the game's ped navmesh (`PATH::_FIND_CLOSEST_NAVMESH_POINT`) and the player's own GPS route length (slot 0, read-only: writing a route into any other slot makes the game assert in 1.0.2.1). A route is only treated as "far" when it is more than four times the straight line plus 250 m; police cars hand long drives (over 130 m) to `TASK_VEHICLE_GOTO_NAVMESH` and keep the road-node relay as a fallback after a stall; the straight-at-the-marker leg is only the last 25 m at 8 m/s. Off-level road nodes (an overpass) count as unreachable, so officers go in on foot; the GPS natives can report no route in some scenes, in which case the navmesh/road-node checks still apply.
- **Doors** read the game's own door table (about 1,250 doors) directly through `vise.memory.read` (VISE 1.1.0+), 24 reads a tick, then unlock and open a door by id and read the open ratio back from the record. If the table cannot be read (changed build offsets), forcing doors is turned off for the session and the log says why; the old `VISE::_DOOR_*` walk is gone.
- **SWAT/NOOSE** use role-based heavy loadouts (rifle/SMG/marksman, NOOSE adds LMG) and, at waypoint scenes, the game's `TASK_COMBAT_HATED_TARGETS` with a HATE relationship group; 911 scenes use per-target combat. There are no standard CQB nodes to script from; the tank and helicopters are script-driven and cannot be enrolled in the game's LAW AI without a native hook.
- **John Wick mode** is BETA and was tuned from logs: native police suppression is active removal rather than a real dispatch block (expect `removed ...` log lines and occasional short hitches); SWAT/NOOSE arrival and the post-wave breather are still limited by spawn distance and traffic. Combat cover is off for the crew in 2.4 (advance flag instead), which keeps the push up at the cost of less cover use.
- **Coast Guard** is BETA: boat driving relies on `TASK_BOAT_MISSION` with a straight-drive fallback; on narrow rivers, piers and under bridges it can still misbehave.
- A roadless dry waypoint gets police on foot; fire, EMS and tow are not sent when no road is within reach.
- About page links are display-only: the phone panel cannot open a browser. If the held phone entity is not found, the call works by sound only.
- Only tested on GTA VI 1.0.2.1 with VISE 1.1.0.

## 🛠️ Development

### 📦 Version and About

The version comes from `packages/shrike/vise.mod.json` (`version`, currently `2.4.0`). `core.luau` reads `vise.mod.version` at runtime (falling back to the generated `about.luau`), so the panel footer, startup log and About page follow it. The manifest's `meta` block (`author`, `license`, `source`, `upstream`, `tagline`, `note`) is generated into `packages/shrike/scripts/lib/about.luau`:

```
python tools/sync_about.py          # regenerate about.luau from meta
python tools/sync_about.py --check  # exit 1 if about.luau is stale
```

Edit `vise.mod.json` and re-run the tool; do not edit `about.luau` by hand.

### 🎙️ Voice lines

The operator clips (`answer`, `police`, `fire`, `ems`, `tow`, `busy`, `bye` in `packages/shrike/assets/`) are generated by [`tools/make_voice.py`](tools/make_voice.py): edge-tts speaks with Microsoft Edge's *Ava* voice (`en-US-AvaMultilingualNeural`), FFmpeg narrows the speech to a phone/radio band and adds a Quindar beep, and each clip is written as 48 kHz mono Opus at 32 kbit/s. To regenerate:

```
pip install edge-tts imageio-ffmpeg
python tools/make_voice.py
```

### 📜 In `vise.log`

Lines start with `shrike: `: calls, the unit sent and where it came from, arrival, what the crew did (threats, backup, SWAT, fires, patients, tow) and why it left. The director logs its decisions (`director: ...`), redeploys, Coast Guard spawns/landings and setting changes are logged too.

## ❤️ Credits

Shrike is based on [Help Me!](https://github.com/keiranross/HelpMe) by keiranross (GPL-3.0). Dispatch, response, director, scenes, escalation, bystander reports, waypoint operations and call-screen changes are by the Shrike fork. The operator's voice uses Microsoft Edge's *Ava* neural voice via [edge-tts](https://github.com/rany2/edge-tts).

## ⭐ Support

If Shrike makes your 911 calls more fun, please **give the repository a star** — it helps other players find the mod and keeps updates coming.

[![Star History Chart](https://api.star-history.com/svg?repos=chencu5958/Shrike&type=Date)](https://www.star-history.com/#chencu5958/Shrike&Date)

## 📄 License

Shrike is free software under the [GNU General Public License v3.0](LICENSE), inherited from Help Me!.
