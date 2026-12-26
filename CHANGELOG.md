# Changelog

All notable changes to Shrike. The mod is a fork of
[Help Me! by keiranross](https://github.com/keiranross/HelpMe) (GPL-3.0);
independent branch, not synced with upstream.

## 2.3.0 - Changes from 2.2.0

- Raised the minimum VISE version to 1.0.0 (no 0.9.x compatibility) and adopted its built-in natives:
- Added law introspection (`VISE::_LAW_GET_PED_STATE`): real wanted level, wanted score and pursuer count read directly from CPedECS_C4A even while the game suppresses the wanted incident; `wanted_state` in `core.luau` merges it with `GET_PLAYER_WANTED_LEVEL`.
- Wanted guard and wanted checks (`main.luau`, `police.luau`) now use the real wanted state: the calm watchdog no longer pulls game police off while stars or pursuers remain; `raise_wanted` logs `wanted: the game did not take N stars (law reads M)` when the game refuses stars; assault/medic/firefighter checks read the real level.
- Added verified weapon info fields (`VISE::_WEAPON_INFO_GET_U32`): `weapon_heat_of` classifies weapons missing from `WEAPON_HEAT` by weapon group (`GROUP_RIFLE`, `GROUP_SMG`, `GROUP_PISTOL`, `GROUP_LAUNCHER`, ...) and carry class, cached per hash; modded or new weapons now count as armed threats correctly.
- Rewrote `doors.luau` on the guarded world door table (`VISE::_DOOR_SNAPSHOT` / `_DOOR_SNAPSHOT_AT` / `_DOOR_GET_POS` / `_DOOR_GET_INFO`): door ids and positions are read once and cached, requests filter the cached list, doors are unlocked/opened by id (broken and hard-locked doors are skipped); no more itemset object scanning.
- Updated README, UPGRADING, release notes and mod description for 2.3.0 and VISE 1.0.0.

## 2.2.0 - Changes from 2.1.0

- Added bystander suspect attribution: for a bad crash reported by a passer-by the other driver is named when there is evidence (that vehicle damaged the victim, or it was moving fast); for a carjacking the driver who took the car; the victim's own car, police and the player are never named.
- Added the police arrest flow for wanted suspects (`wanted_poll`): officers drive after the suspect's car, get back into their own car if needed, order a stopped driver out, chase on foot and arrest with `TASK_ARREST_PED`; arrest / down / got-away are logged and the scene winds down shortly after an arrest.
- Wanted suspects shared as `"wanted suspect"` leads: the pursuit code follows them by car, helicopter or boat with line of sight, and air/boat gunners never shoot them; if the suspect turns hostile they become a normal threat.
- Added `player_crash_exempt` setting (Settings -> Crash exempt, default on): a bad crash caused by the player's own vehicle is skipped by the bystander report (no police, no EMS, nobody named); with it off the crash is reported as usual but the player is still never named.
- Added `bystander_reports` setting (Settings -> Bystander 911, default on): off stops all bystander reports (burning cars, carjackings, bad crashes, armed strangers, brawls) so only calls you make and the response director bring units out.
- Moved the Tank switch from Settings to the Beta tab (same `tank_support` key, still off by default); Settings stays 12 rows, 6 a page.
- Reworked the Settings page: paged 6 rows a page with a `PAGE x/y` counter, the selected row's detail in its own box, and Reset all settings / About Shrike pinned below the list; added the Crash exempt row.
- Fixed `dispatch.luau` calling `water_z` before its local declaration, which made the first 911 call fail with `attempt to call a nil value` and stopped `on_tick`.
- Version now comes from one place: `vise.mod.json` `version` at runtime, with the generated `about.luau` as fallback; `tools/sync_about.py` writes version + `meta` together and `core.luau` no longer hardcodes a version string.
- Added `M.mark_suspect` and made `M.call_police` return the unit it sent; added `bystander_reports` and `player_crash_exempt` to `SETTINGS`.
- Updated README, UPGRADING, 1.txt (mod platform description) and release notes for 2.2.0.

## 2.1.0 - Changes from 2.0.0

- Added the incident/scene system: multiple 911 calls and waypoint scenes in different areas run side by side with separate lead units, escalation pools, threat/alert lists and directors; added cross-scene redeploy when a scene is cleared.
- Added `director.luau`: pressure-based response sizing, heavy-wave pacing, regroup after a wipe, air/tank timing and chase support for fleeing suspects; replaced fixed heat thresholds and the old fixed unit pool.
- Added Coast Guard boats (`coast_guard`, BETA): water 911 calls and water waypoints, boat patrol circling and firing, dry-shore landing, spawn clearance, driving task fallback; no K9 on boats; gated behind the new BETA tab.
- Added suspect pursuit: foot, car, helicopter and boat pursuit with line of sight / last-known-spot tracking; widened chase/engage ranges while the player is wanted.
- Reworked the wanted guard: police-ignore is only held while a game officer fights the player, and setting wanted clears it first; fixed wanted levels being dropped and game police not responding.
- Medics/firefighters hurt or killed on scene now count as heavy pressure and raise the wanted level.
- Added waypoint reachability survey (fire/EMS/tow not sent to roadless waypoints), height-aware arrival/anchors, spawn clearance for boats, dry-land landing and water-edge dismount.
- Added the BETA tab, scene switcher, unit-list paging, About page, version footer, manifest-driven version (`vise.mod.version`) and the manifest `meta` block with `tools/sync_about.py` generating `about.luau`.
- Added `about.luau` and `director.luau`; added `coast_guard` to `SETTINGS`.
- Fixed K9 spawning in water and not following the handler; K9 is now brought out on dry ground beside the handler.
- Fixed redeploy carrying pursuit/leg state (pursuit hold, relay counters, log flags) into the new scene.
- Updated README, UPGRADING and release notes for 2.1.0.

## 2.0.0 - Changes from 1.0.0

- Replaced the flat `scripts/shrike.luau` and `scripts/shrike/` install with a VISE one-folder package under `packages/shrike/`.
- Split the single script into 9 Luau modules and moved audio and images to `packages/shrike/assets/`.
- Added the Shrike panel (Status and Settings pages) with settings persisted through `vise.storage`.
- Added map waypoint dispatch, waypoint assault, traversal of building interiors, the shared door pool and on-foot spawning for roadless waypoints.
- Added automatic ambulance and fire dispatch, bystander-reported incidents, wanted punishment, K9 support and the optional `tank_support` setting.
- Removed `native_dispatch`; all units are Lua units within a fixed pool.
- Improved arrival (height-aware scene checks), stuck-unit recovery, building search performance and phone button handling.
- Replaced the 1.0.0 Piper voice clips with Microsoft Edge *Ava* neural voice lines generated by `tools/make_voice.py` (edge-tts + FFmpeg radio processing) and documented the voice pipeline in the README.
- Updated background art, icon and README for the package layout.

## 1.0.0

- Initial public release: a 911 app and contact for GTA VI on VISE (Police / Fire / Ambulance / Tow Truck), area-based dispatch, active search, weighted escalation, tank and armed helicopter support, and a custom call screen.
