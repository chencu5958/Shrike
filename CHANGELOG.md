# Changelog

All notable changes to Shrike. The mod is a fork of
[Help Me! by keiranross](https://github.com/keiranross/HelpMe) (GPL-3.0);
independent branch, not synced with upstream.

## 2.3.1 - Changes from 2.3.0

- Fixed tactical and patrol body armour: `PED::SET_PED_ARMOUR` is not armour in 1.0.2.1 (a repurposed CPedECS_C3E timer native, per VISE's validator), so SWAT/NOOSE and the shotgun patrol officer spawned with no armour at all while the code said 100 and 50. All six body zones are now set with `PED::_FORCE_SET_PED_ARMOUR_ON_BODY_PART` (`set_armour` in `main.luau`).
- Fixed the call screen latching onto the wrong phone: model hashes are 64-bit in 1.0.2.1, but `MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED` and `ENTITY::GET_ENTITY_MODEL` were read as `u32`, so only the low half was compared. Both sides now use `h->u64`.
- Removed a stub native from the phone drawing path: `HUD::GET_DEFAULT_SCRIPT_RENDERTARGET_RENDER_ID` returns a constant 0 in 1.0.2.1, so the default script render target is taken as a constant instead.
- Performance: entity scans are cached for a tenth of a second (`near` in `core.luau`), so every unit, the threat scan, the game-cop scan and the bystander scan of one tick share one itemset pass instead of each repeating it. The cache expires long before the next 0.5 s poll, so a unit's "before" spawn snapshot never changes under it.
- Performance: `people_near` builds the crew set once per call instead of walking every unit and crew again for each person in the list.
- Performance: the unit list is polled a quarter at a time on 0.125 s ticks (`main.luau`): every unit is still polled once per 0.5 s, in the same order and with the same poll counters, but the per-unit scan and threat work no longer lands on one tick as a 30-50 ms spike.
- Performance: a person already known to be fighting is re-tested every 4 s instead of on every poll. The per-officer combat loop was the expensive half of the threat scan; the 6 s cool-down still lets a finished fight go, so a scene's heat can drop again.
- Police pathing: a search spot is put on the game's ped navmesh (`PATH::_FIND_CLOSEST_NAVMESH_POINT`) before the walk task is issued, so officers no longer walk at a wall, fence or canal until the 1.2 s stall kick shoves them sideways.

## 2.3.0 - Changes from 2.2.0

- Raised the minimum VISE version to 1.0.0 (no 0.9.x compatibility) and adopted its built-in natives:
- Added law introspection (`VISE::_LAW_GET_PED_STATE`): real wanted level, wanted score and pursuer count read directly from CPedECS_C4A even while the game suppresses the wanted incident; `wanted_state` in `core.luau` merges it with `GET_PLAYER_WANTED_LEVEL`.
- Wanted guard and wanted checks (`main.luau`, `police.luau`) now use the real wanted state: the calm watchdog no longer pulls game police off while stars or pursuers remain; `raise_wanted` logs `wanted: the game did not take N stars (law reads M)` when the game refuses stars; assault/medic/firefighter checks read the real level.
- Added verified weapon info fields (`VISE::_WEAPON_INFO_GET_U32`): `weapon_heat_of` classifies weapons missing from `WEAPON_HEAT` by weapon group (`GROUP_RIFLE`, `GROUP_SMG`, `GROUP_PISTOL`, `GROUP_LAUNCHER`, ...) and carry class, cached per hash; modded or new weapons now count as armed threats correctly.
- Rewrote `doors.luau` on the guarded world door table (`VISE::_DOOR_SNAPSHOT` / `_DOOR_SNAPSHOT_AT` / `_DOOR_GET_POS` / `_DOOR_GET_INFO`): the table is snapshotted once per session, ids are resolved in small slices (12 per frame) and cached, unstreamed doors are retried on the next request, doors are unlocked/opened by id (broken and hard-locked doors are skipped); no more itemset object scanning or periodic rescan hitches.
- Added GPS route length for waypoint dispatch (`PATH::GET_GPS_BLIP_ROUTE_FOUND` / `GET_GPS_BLIP_ROUTE_LENGTH` and `PATH::_HAS_ROUTE_IN_GPS_SLOT` / `_GET_ROUTE_LENGTH_IN_GPS_SLOT` slot 0): the dispatch log shows `GPS route N m (straight M m)` (or `GPS route unavailable` when the game reports no route), and when the real route is much longer than the straight line (overpass, barrier, other level) waypoint cars park at the road node and walk instead of driving straight at the marker.
- Fixed waypoint assault cars ramming walls and taking long to dismount: the straight-at-marker task is only issued when the car has reached the nearest road node or is already within 18 m of the marker (a car merely passing within 45 m is no longer sent off-road), and a waypoint car within 60 m that fails to get 2 m closer in 4 s (wall, fence, kerb, another level, or wheels spinning against an obstacle) stops there and sends the crew in on foot; the stopped-near-waypoint bail-out also triggers after 3 s instead of 7 s.
- Added navmesh auxiliary positioning for waypoint dispatch (`PATH::_FIND_CLOSEST_NAVMESH_POINT`): the survey finds the closest walkable navmesh point to the marker (the game's own ped navmesh), logs `navmesh point N m from the marker (off navmesh)` when the marker is off it, and the car aims at the road nearest that reachable point and takes its final straight leg to it instead of the raw marker behind a wall or on another level.
- Fixed waypoint cars spawning on an overpass far from the scene and looping the ramps: a road node on another level (height difference beyond `LEVEL_M`) no longer counts as reachable by car, so such waypoints get officers on foot at the navmesh point (backup and NOOSE too) instead of a car; the same-level spawn search now widens to 100-200 m before ever accepting another level, the survey log shows the off-level node height, and the spawn log shows the car's height when it differs from the site.
- Added **John Wick mode** (BETA tab, off by default): infantry-only CQB response - the director never sends air support or the tank, sends no patrol replacements (all ground slots go to SWAT/NOOSE), heavy waves arrive every 3 s and up to two vans at a time, the heavy target gets +2 vans (up to 8), regroup after a wipe is 6 s and the ground budget rises to 14.
- John Wick mode CQB extras: native game-hook police car/officer spawns are blocked through `vise.spawn` while a Shrike police scene runs (Shrike's own spawns pass), and any native officers or police cars that still appear near a wanted player (the game's dispatch does not use the hooked spawn paths) are removed outright within 100 m - their car is taken with them via `PED::GET_VEHICLE_PED_IS_USING`, empty native police cars are swept by model, and every Shrike crew handle and vehicle handle is excluded so Shrike's own units are never touched; if the player gets wanted stars without calling 911, Shrike starts a police scene on the player by itself (the crew turns on the wanted player and the director scales SWAT/NOOSE with the wanted level, one shooter's worth per star); if the player gets more than 140 m from every live officer with no officer having line of sight, a 20 s evade countdown starts (shown as `EVADING (N s)` on the phone STATUS panel), the director stops sending waves, and when it runs out the wanted level is cleared and the units withdraw.
- Fixed John Wick heavy waves: a van still loading was counted as a dead heavy unit (empty crew table), making the director send an extra double wave at once; the heavy bonus now only applies once the fight already qualifies for heavy units (a lone suspect stays a patrol matter), and wave numbers count dispatches instead of vans (1, 2, ... instead of 2, 4, ...). The attack-offence log now only prints when the wanted level is actually raised.
- Fixed Shrike phone UI taps feeling dead: the 911 and Shrike home tiles now answer while a finished call screen is still showing (`sent`/`ended` reset to idle on tap), and the key debounce is per action instead of a global 0.12 s lockout, so tapping a direction and confirm right after no longer drops the confirm.
- John Wick mode pushes harder: tactical vans stop 24 m from the player (patrol 30 m) instead of 50-55 m so the crew reaches the fight in seconds; cover use stays on (the game's combat AI picks cover situationally, and the closer drop plus offensive movement keeps the push up without a blind charge); the native-police cleanup log is throttled to 15 s instead of 3 s. The fleeing-suspects director branch now also receives the John Wick flag, so it no longer sends a helicopter or uses the 18 s regroup in John Wick mode. John Wick mode raises the heavy van total cap for a scene to 24 (ordinary 16) so long CQB fights do not run dry early, and the empty-car cleanup log is throttled to 30 s when no native officers were removed.
- Wanted stars raised by the player-attacks-officer rule are now re-applied for a few polls when the game reads back 0 right after `SET_PLAYER_WANTED_LEVEL` (the stars had failed to stick and the calm guard pulled the game's cops off again); the failure is only logged after the retries.
- Lead handover no longer waits for the next wave to dismount: when every officer of a scene's lead is down and the only live units of that scene are still driving in (or redeploying) with crew in the car, the first of them takes over immediately and inherits the dead lead's scene (heat, waves, anchors, threats); arrival no longer overwrites an inherited scene, and a promoted unit that fails on the way passes the lead on instead of leaving the scene without one.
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
