# Changelog

All notable changes to Shrike. The mod is a fork of
[Help Me! by keiranross](https://github.com/keiranross/HelpMe) (GPL-3.0);
independent branch, not synced with upstream.

## 2.4.0-Alpha (⚠️Unreleased) - Changes from 2.3.0

### Crashes

- **A private GPS slot is not possible in 1.0.2.1.** Slot 0 is the player's waypoint and slot 1 the game's missions; a route started in any other slot makes the game assert inside its own `PATH::_START_SCRIPTED_GPS_ROUTE` and takes the process down (breakpoint exception at game image `+0x03C22D03`, from that native's entry `+0x03C171A9`, in a crash dump taken while a police unit was dispatched, 2026-12-27). The code that tried it has been removed rather than left switched off; the only route the mod reads is the player's own, in slot 0, read-only (`gps_route_length`).

### Driving

- **Police driving: the game drives, the script only watches.** A target further than 130 m is handed to the game's own vehicle task, `TASK_VEHICLE_GOTO_NAVMESH` (`h,h,v3,f32,u32,f32`, corroborated in VISE), which pathfinds on the game's navmesh; the old 120 m road-node relay (which dropped legs in fields, on the wrong bank or on a ridge) is only the fallback, taken after the navmesh drive stalls once (`u.drive.fell_back`). The navmesh drive switches itself off for the session after two units fail with it (`navmesh_failed` in `dispatch.luau`, log: `the navmesh drive did not work twice, sticking to road legs for this session`). No route is computed by the script at any point; tow trucks keep the road legs because they drive as traffic.
- Fixed waypoint cars dropping the crew on a corner: the "as close as it will get" rule (no 2 m gained in 4 s within 60 m) also ran while the car was still rolling, so a route that bent round a block or down a one-way street counted as blocked and the crew got out 40-60 m short (`blocked 60 m` in the log). The rule now only runs while the car is crawling (3 m/s or less) and resets when the car drives on. `bail_out` also logs how many unit cars are queued within 20 m, so a traffic jam and a wall are told apart.
- Fixed a car on an overpass counting as on scene: the 7 m height window accepted a deck 6-8 m up, so a unit on the bridge over the scene let its crew out up there. A car 4-12 m above an anchor that itself sits at street level is now treated as another level (`same_level` in `main.luau`).

### Officers, weapons and doors

- **The crew was unarmed, and the weapon it was given was never selected** - the two halves of "the police do not fight". A scripted ped spawns with whatever its outfit carries and these outfits carry nothing, so the officers stood in the open with their fists out while the gang shot at them (`draw_weapon` had always found `GET_BEST_PED_WEAPON` empty and returned silently). `give_gun` (`police_ctx.luau`) now hands one over with `VISE::_GIVE_ITEM_TO_PED` (pistols for patrol, rifles for SWAT/NOOSE, hashes from this build's own catalog) retries every 10 s while the ped still carries nothing, and logs the first give. The give alone was not enough: `GET_BEST_PED_WEAPON` can stay 0 for a weapon handed over that way even though the ped owns it and would draw it in combat (VISE cookbook), and `draw_weapon` believed that answer, so every `assault debug` line still said `NO GUN`. `give_gun` now returns the hash it gave, `draw_weapon` selects that hash directly with `SET_CURRENT_PED_WEAPON`, and the debug line counts a given weapon as armed.
- **A call to the player took half a minute to become a fight.** With armed suspects who were not shooting yet, the crew stayed in the warn-and-arrest branch: `TASK_HANDS_UP` every 3-5 s, one suspect after another, and the branch returns before any combat task. A suspect still standing 8 s after the warning is now put into the threat list (`police unit: an armed suspect did not put the weapon down - engaging`) and the normal combat loop takes over.
- Fixed officers walking into a building to reach a target being counted as a stalled fight and turned into searchers: the walk-in task was cleared every few seconds and they never reached the target. An officer walking in (6 s) is now exempt from the stall rule.
- **Doors a police crew could not force, and a door the game refused looked opened.** The door pool skipped every door whose flags said `broken` or `hard locked`, but the player can shoulder several of those open by hand, so the crew stopped at the doorway and never searched the building (`target=10..33 m inside` in the log). Every closed door is now attempted (`_REQUEST_SET_DOOR_FLAGS` + `_SET_DOOR_OPEN_RATIO`), and because those two calls are fire-and-forget the result is read back ~1.2 s later with `VISE::_DOOR_GET_INFO` (open ratio, target ratio, flags): the log says `forced door is open (ratio 1.00, flags 0x...)` or `forced door did NOT open (...)`, a refused door goes back into the opened set and is retried at most three times, and the first attempt on a broken or hard-locked door logs its flags.
- **Officers walked 169 m into nothing.** A ped inside an interior can report its position in the interior's own space, hundreds of metres from the building, and the assault walk-in task sent the officer to exactly those coordinates: it never arrived, the walk task stayed on (`fightTask=7`) with no target (`target=none`), and the whole crew sat in that branch for the rest of the call. The walk now goes to the entrance of that interior - `nearby_interiors` already has it in world space, matched by interior id - with the door request at that doorway; when the target's interior is not one near the waypoint the crew stays outside and the log says so once. The threat scan drops such people as well (it keeps only targets within the waypoint reach, `DISTRACTION_FAR_M` = 45 + 55 m), so they cannot fill the list with unreachable entries in the first place.
- **The crew picked targets by crew slot, not by who was shooting at them.** Each officer took `cands[(i-1) % #cands]` after a distance sort, so with 39 threats in the list a man was handed the second-farthest one while the shooter in front of him went unopposed (the log's `fightTask=1 shooting=false gun target=44 m inside` lines: the whole crew walking into a doorway). Selection is now: threats within 70 m only, nearest first, line of sight checked for the nearest four, the nearest visible target nobody else in the unit has taken this poll (so the unit spreads over the crowd instead of piling on one man), and the previous target is held only while it is still a visible pick within 8 m of the best one.
- **Officers now answer a shooter who is outside the 70 m pick range.** The range was fixed at 70 m, so a man standing in the open 90 m away and firing at the officers outside a building stayed unpicked: the crew kept working the doorway while he shot at them. Reach is 120 m while the scene is under fire - an officer of the crew was hit (`sc.pressed_s`), or the sweep saw someone in `PED::IS_PED_IN_COMBAT` with an officer of the scene (`inc.under_fire`, no hit needed, cleared 6 s after the last sighting). Inside 70 m nothing changes, and the shooter is only picked when he is the best visible target, so a man 15 m in front still comes first.
- **Attacking the police did not put the player on wanted.** The check used `ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY` - "the *last* damage on this entity came from ..." - and in a firefight an officer is hit by someone else a moment later, so by the next half-second poll the record pointed at the gang and the player's hit was never seen: no stars, and no line in the log at all. Every damage check now uses `ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY` (true until cleared, and the code clears it right after acting), and `melee_tick` reads it as "hit since the last poll" by clearing the player's record after each hit, so one old punch cannot keep a melee fight alive. A debug line says `wanted: the player hit a <service> crew officer (dmg N, punish true)` on every hit, so the next log shows whether the hit was seen at all.
- **The police dog ran away when the fight started.** The K9 was spawned, shown and then only ever handed a charge or a follow task: nothing set its combat or flee attributes, so the game's own AI took over at the first gunshot and the dog bolted. It now gets the same `police_ready` setup as the officers, the COP relationship group (the crew is friendly) and event blocking, so it only does what the K9 block in `police_poll` tasks it with; the charge is logged (`k9 unit: the dog is charging a threat N m away`).
- **Weapon records are dropped one handle at a time, cap 512.** `police_ctx` remembers the weapon it gave each ped; the table is cleaned per handle - gone or dead first, then the oldest, never the one being written - in a rotating slice of 64 per prune, so a full table is not a one-tick hitch.
- Fixed the tank cannon and the helicopter gunners firing through walls: both now check `ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY` before shooting and log `no shot: no line of sight` / `no shot from the air: no line of sight` instead of firing at a target that had already run inside.
- Fixed the support helicopter flying into a bridge or a tunnel roof: it followed the player's height plus 28 m, so a player standing under a deck pulled it straight down through the structure. It now holds the last commanded height and stays at least 45 m above the player while they are indoors or under cover (`air_poll` in `police_support.luau`).
- Fixed an assault waypoint filling its own search queue: a threat that merely cooled off pushed a "suspect last seen" anchor each time, so officers went off searching dead ends while the crowd stood in front of them. The area sweep re-acquires those people, so no anchor is pushed in assault mode.
- **The crew was told to take cover and to advance at the same time.** `police_ready` turned `SET_PED_COMBAT_ATTRIBUTES(o, USE_COVER)` on for every officer, while the fight task was handed the threat flag `16` ("advance and shoot"): the two settings pulled in opposite directions, so a patrol pair sat behind the car and never closed the distance and the heavies hung back with them. Cover is now a patrol setting only - SWAT, NOOSE and the tank crew get the advance flag instead (`threat_flags_for` in `police.luau`, used by the officers' own `TASK_COMBAT_PED` and by `Eng.task_self_def`, which now takes the flags as an argument).
- **Nobody searched while the crew fought.** `engage_slots` was the crew size, so every officer went into the fight and a building was never entered while one suspect was still in the open - and the searcher branch below it could not be reached at all. A crew of three or more now keeps one officer out of the fight while threats are live (`engage_slots = ncrew - 1`), and that officer walks the search spots; crews of one or two are unchanged, and so is the mass hostility of the rest.
- **An officer walking into a building the game would not let him enter stood in the doorway for the rest of the call.** The walk-in task was re-issued every 2 s and nothing ever checked whether the officer was getting anywhere. A walk that gains less than 2 m in 4 s is now treated as stalled: the doors are requested at the officer's own feet (10 m) instead of at the entrance that may be behind him, and on the second stall the target is handed over as an entity (`TASK_GO_TO_ENTITY`, 2.6 m/s) so the game's own ped navmesh picks the doorway; the walk speed went from 1.8 to 2.6 m/s so it keeps up with the crew. The retry count resets once he is inside.

### Dispatch and scenes

- **Mutual aid: a crew whose own call is quiet now drives over to a fight next door.** `P.aid_target` (`police.luau`) picks the nearest ped some scan has marked hot (`police_scan.HOT`, 20 s cool-off) within 200 m of the car and more than 40 m away, and only for a police crew whose own incident has no live threats - not a waypoint distraction, not air or the tank, not a crew already on foot. The drive branch in `main.luau` then moves `u.site` to the fight and resets the drive state (`M.drive_reset`), so the existing drive, arrival and scene-start code takes the crew there: nothing new is spawned and no task is issued by hand. The log says `police unit: mutual aid - a fight N m away, diverting`, and the same fight is not chased again within 25 s.
- **A crew called for something else now joins a fight it is standing in.** Threat lists are per incident, so the officers of one call never saw the fight another scene was in: they stood next to it with an empty target list (the `assault debug` line said `target=none`) until their own call was over. Every scan now also writes its hot peds to one module-wide list (`police_scan.HOT`), and each unit copies the nearby fresh ones into its own list (within 130 m of the player or of its crew) and logs `police unit: a fight nearby (another scene) - joining in`. Units of the same call already shared the list through the incident, so backup, SWAT and NOOSE pile in as before; a crew does not divert from its own job, it only fights what is within reach.
- **NPC reports went silent while any crew was on scene.** `bystander_tick` returned as soon as a police unit that was not `gone` had its scene anchor within 300 m of the player, and a unit with no anchor fell back to the player's own position - distance 0 - so one unit anywhere silenced every report (burning car, carjacking, bad crash, armed stranger) for as long as it existed. A unit with no anchor is now measured at its own position, and the "someone is beating you up" report is exempt from the check: a crew on scene only reacts to armed targets, so that is exactly the report they cannot pick up themselves (the branch also sends the nearest idle game officer to arrest the attacker and calls 911).
- **A wiped crew left a unit on the phone panel.** When every officer of a unit was down, the unit stayed in `out` until the quiet timer ran out (up to a minute) and kept showing its last status (`backup called`). It now ends as soon as no crew member is alive, and hands the car and the bodies back to the game instead of deleting them, so the street keeps the wreck and the corpses and the panel stops claiming a unit that no longer exists.
- **Released peds kept their ten-minute no-cleanup block.** The crew and the K9 are spawned with `_BLOCK_PED_CLEANUP_FOR_TIME(KEEP_S = 600 s)`, so a corpse or a leftover officer handed back to the game could not be cleaned for ten minutes and kept counting against the entity budget. Releasing a ped now clears that block (`_BLOCK_PED_CLEANUP_FOR_TIME(p, 0.0)`, peds only, checked with `GET_ENTITY_TYPE`), and the game takes it as soon as it is out of view; vehicles never had the block and are untouched.
- **A scene now has a maximum active range.** `ACTIVE_M` (500 m, `core.TUNING.active_m`) bounds how far a scene may run from the player: past it the unit is handed back to the game - released, not deleted - so its cars and crew keep going as ambient traffic the game culls instead of being polled for the rest of the session. A normal 911 call anchors on the player and never trips it; a waypoint call does, and one further than 500 m away is dropped on the first poll (`out of the active range (N m from you)`), so marking a far waypoint and calling police there no longer keeps a scene alive across the map. Set `active_m` higher, or to 0, to turn the rule off. Deliberately **no** cap on how many crews may be called: the fight is meant to become a mess, only the area is bounded.

### Settings and UI

- **Mode switches are live.** Everything the phone panel changes is read at use, not at load: `OPT.john_wick` is checked per spawn request and per poll, `OPT.assault` / `OPT.k9` / `OPT.bystander` per poll, so John Wick mode, waypoint assault, the K9 and the rest can be switched in the middle of a wanted level without reloading the package.

### Diagnostics

- Better diagnostics for the next log: `assault debug` now prints (it counted `#sc.threats`, which is always 0 on a handle-keyed table) with each officer's fight task, whether it is shooting, whether it holds a gun and how far away (and inside a building) its target is; `a threat lost` says why it went (no position / out of reach / not fighting for N s); 

### Performance

- Entity scans are cached for a tenth of a second (`near` in `core.luau`), so every unit, the threat scan, the game-cop scan and the bystander scan of one tick share one itemset pass instead of each repeating it. The cache expires long before the next 0.5 s poll, so a unit's "before" spawn snapshot never changes under it.
- `people_near` builds the crew set once per call instead of walking every unit and crew again for each person in the list.
- The unit list is polled a quarter at a time on 0.125 s ticks (`main.luau`): every unit is still polled once per 0.5 s, in the same order and with the same poll counters, but the per-unit scan and threat work no longer lands on one tick as a 30-50 ms spike.
- A person already known to be fighting is re-tested every 4 s instead of on every poll. The per-officer combat loop was the expensive half of the threat scan; the 6 s cool-down still lets a finished fight go, so a scene's heat can drop again.
- **The stutter was the door table, not the police AI.** Every `VISE::_DOOR_*` call is a guarded walk of the whole 1250-door table (2-8 ms), and the code snapshotted all 1250 doors and resolved them slice by slice: about three seconds of native time spread over a minute of 13-38 ms ticks (`perf: doors 38.8 ms` right before a 40 ms hitch, while `units` and `scan` stayed at 3-4 ms). All of it answered one question - which doors are near this point - which `VISE::_DOOR_FIND_NEAREST (x,y,z,r)` answers in a single call. The snapshot, the slice scan, the per-job flag reads and the 45 m sweep are gone: a request is one lookup plus the two calls that unlock and swing the door, at most one door native per tick, and nothing runs between requests. The waypoint asks for the door within 15 m (was a 45 m sweep of every closed door on the block), and an officer stalled at a doorway asks again at his own feet (4-12 m).
- A search spot is put on the game's ped navmesh (`PATH::_FIND_CLOSEST_NAVMESH_POINT`) before the walk task is issued, so officers no longer walk at a wall, fence or canal until the 1.2 s stall kick shoves them sideways.

### Fixed in passing

- Fixed units vanishing in front of the player when they left on their own: `finish` deleted the car in the same frame as the drive-away task, so "driving off" and "flying off" never happened. A unit that leaves under its own power is now released to the game instead (`release_script_entity` in `dispatch.luau`), keeps its task, drives or flies off as ambient traffic and is culled by the game once out of range; a helicopter first gets a far point to fly to (`P.air_leave`) so it does not hang over the player. Failed spawns and stuck units are still deleted outright.
- Fixed tactical and patrol body armour: `PED::SET_PED_ARMOUR` is not armour in 1.0.2.1 (a repurposed CPedECS_C3E timer native, per VISE's validator), so SWAT/NOOSE and the shotgun patrol officer spawned with no armour at all while the code said 100 and 50. All six body zones are now set with `PED::_FORCE_SET_PED_ARMOUR_ON_BODY_PART` (`set_armour` in `main.luau`).
- Fixed the call screen latching onto the wrong phone: model hashes are 64-bit in 1.0.2.1, but `MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED` and `ENTITY::GET_ENTITY_MODEL` were read as `u32`, so only the low half was compared. Both sides now use `h->u64`.
- Removed a stub native from the phone drawing path: `HUD::GET_DEFAULT_SCRIPT_RENDERTARGET_RENDER_ID` returns a constant 0 in 1.0.2.1, so the default script render target is taken as a constant instead.

### Internal (no behaviour change)

- The ten drive-watchdog fields a unit carried (`stuck_n`, `prog_x/y/at`, `wp_flat_min/at`, `slow_n`, `repos_tried`, `node_done`, `blind_n`, `blind_cap_logged`, `relay`, `nav_drive`) are one `u.drive` table built by `dispatch.new_drive()` and reset by `M.drive_reset(u)`; `dispatch.luau` and `main.luau` only read and write `u.drive.*`, and `mode` / `fell_back` replace the two booleans. Same shape as the `DriveState` in `DESIGN.md`, so the Rust port starts from a fixed struct instead of ten loose flags.
- `police.luau` is split by responsibility, 2976 → 1670 lines, same code paths and the same log lines: `police_ctx.luau` (224) holds what more than one module needs - interior detection, the crew's weapons (`give_gun`, `draw_weapon`, the given-hash table) and the shared lead list; `police_scan.luau` (430) the shared threat sweep, the waypoint sweep and the module-wide hot list; `police_search.luau` (509) the foot walk, building search, pursuit and arrest; `police_support.luau` (337) the tank, air and automatic support; `police_engage.luau` (117) turning an officer on the player, the combat task it re-issues and the hostile relationship group. Requires are one-way (ctx → core; scan → core + ctx; support → core + dispatch + ctx; search → core + dispatch + doors + ctx + support; engage → core), so none of the five needs the other four back; `police.luau` keeps the `police_poll` orchestration, the crash / bystander / lead ticks, `merge_scene` and `police_ready`.
- The seven parallel per-officer tables (`searcher`, `spot`, `tasked`, `task_target`, `shot_at`, `walk_at`, `assault_stall`) are one `sc.off[h]` record, created on first read by `Ctx.off_of(sc, h)` - the `Officer` view of `DESIGN.md`. A dead officer's whole record is dropped in the search pass instead of only his spot.
- Diagnostics have a switch: `C.DEBUG = false` in `core.luau` silences the debug lines (the `assault debug` state line and `a threat`), and `C.log_every(key, seconds, line)` replaces the hand-rolled `xxx_log_at` timers for "officers pulled off the player", "a fight nearby" and "an attacker turned on the officers"; the key is the scene table, so the throttle is per scene without another field.
- `C.TUNING` is the one table of numbers the behaviour depends on (threat radii and cool-off, distraction radius, engage retry / retarget / stall timers, search timings, heat cool-off, arrival and keep timers), and `DISTRACTION_M` / `DISTRACTION_FAR_M` moved out of `police_scan` into core so there is a single copy. The director's pacing numbers stay in `director.CONFIG`, the same idea one layer up and what the Rust Core reads next to this table.

- Mutual aid skips boats and anything on foot; the shared log throttle (`C.log_every`) is capped so its key map (usually a scene table, one per unit) cannot grow for a whole session; the scene table no longer carries the seven fields step 3 replaced (`tasked`, `task_target`, `spot`, `shot_at`).
- The `engage_slots` branch was dead (it was set to the crew size, so `i > engage_slots` could never be true and every officer engaged). It is live again now that a crew of three or more keeps one officer searching, and it is the only thing that pulls an officer off the fight other than the stall rule.
- The cross-scene threat merge (`police_scan.HOT`) runs once a second instead of on every poll: it costs one `position()` per fresh entry per unit per poll.
- The K9 charge task is only re-issued when the target changes. Re-issuing it every 2 s restarted it, and a restarted charge task never arrives - the same trap as the officers' fight task; following the handler clears the target.
- The `wanted: the player hit a <service> crew officer` line now prints the wanted level, so a hit that does not raise the stars (the player is already on 2+) reads as such instead of looking like a miss.
- **Every number the behaviour depends on now has exactly one home, and one entry point.** Five constants were exported by `core.luau` and imported into seven modules without ever being read - `BACKUP_EVERY_S` (30 s), `BACKUPS_MAX` (3), `HEAT_BACKUP`, `HEAT_SWAT`, `HEAT_NOOSE` - and one of them had already drifted from the number that actually paces the game (`director.CONFIG.backup_every_s` = 20 s), so tuning the dead copy did nothing. They are gone; the live pacing numbers stay in `director.CONFIG` and the gameplay numbers in `core.TUNING`, with no key in both. `Director.step(state, snapshot, cfg?)` now takes its config as an argument (default `CONFIG`, so every existing call is unchanged), and `main.luau` builds the single entry point once, by reference: `C.CONFIG = { tuning, director }`. The Rust Core maps that to one `Config { tuning, director }` struct instead of re-deriving constants, and Extend reads the same table.

## 2.3.0 - Changes from 2.2.0

### Added

- Law introspection (`VISE::_LAW_GET_PED_STATE`): the real wanted level, wanted score and pursuer count are read from CPedECS_C4A even while the game suppresses the wanted incident; `wanted_state` in `core.luau` merges it with `GET_PLAYER_WANTED_LEVEL`.
- Verified weapon info (`VISE::_WEAPON_INFO_GET_U32`): `weapon_heat_of` classifies weapons missing from `WEAPON_HEAT` by weapon group (`GROUP_RIFLE`, `GROUP_SMG`, `GROUP_PISTOL`, `GROUP_LAUNCHER`, ...) and carry class, cached per hash, so modded or new weapons count as armed threats correctly.
- GPS route length for waypoint dispatch (`PATH::GET_GPS_BLIP_ROUTE_FOUND` / `GET_GPS_BLIP_ROUTE_LENGTH`, and `_HAS_ROUTE_IN_GPS_SLOT` / `_GET_ROUTE_LENGTH_IN_GPS_SLOT` slot 0): the dispatch log shows `GPS route N m (straight M m)`, and when the real route is much longer than the straight line (overpass, barrier, another level) the car parks at the road node and the crew walks. Slot 0 is still read-only; 2.4.0 removed every attempt to start a route in another slot (see the crash entry there).
- Navmesh auxiliary positioning for waypoint dispatch (`PATH::_FIND_CLOSEST_NAVMESH_POINT`): the survey finds the closest walkable navmesh point to the marker, logs `navmesh point N m from the marker (off navmesh)` when the marker is off it, and the car aims at the road nearest that point and takes its final straight leg to it instead of the raw marker behind a wall or on another level.
- **John Wick mode** (BETA tab, off by default): infantry-only CQB response - the director never sends air support or the tank, sends no patrol replacements (all ground slots go to SWAT/NOOSE), heavy waves arrive every 3 s and up to two vans at a time, the heavy target gets +2 vans (up to 8), regroup after a wipe is 6 s and the ground budget rises to 14.
- John Wick CQB extras: native game-hook police car and officer spawns are blocked through `vise.spawn` while a Shrike police scene runs (Shrike's own spawns pass); native officers or police cars that still appear near a wanted player are removed within 100 m, their car taken with them (`GET_VEHICLE_PED_IS_USING`) and empty native police cars swept by model, with every Shrike crew and vehicle handle excluded; a wanted player without a 911 call gets a Shrike scene started on him (the crew turns on him, the director scales SWAT/NOOSE one shooter's worth per star); more than 140 m from every live officer with no line of sight starts a 20 s evade countdown (`EVADING (N s)` on the phone STATUS panel), stops the waves, and clears the wanted level and withdraws the units when it runs out.

### Changed

- Minimum VISE version raised to 1.0.0 (no 0.9.x compatibility).
- Wanted guard and wanted checks (`main.luau`, `police.luau`) use the real wanted state: the calm watchdog no longer pulls game police off while stars or pursuers remain, `raise_wanted` logs `wanted: the game did not take N stars (law reads M)` when the game refuses stars, and the assault / medic / firefighter checks read the real level.
- `doors.luau` on the guarded world door table: a request resolves the closest streamed door with `VISE::_DOOR_FIND_NEAREST`, unlocks it with `OBJECT::_REQUEST_SET_DOOR_FLAGS` and swings it with `OBJECT::_SET_DOOR_OPEN_RATIO`, then reads the ratio back with `VISE::_DOOR_GET_INFO` to see whether the game accepted it. No snapshot and no per-session scan: doors are found where an officer stands, not cached by position.
- John Wick mode pushes harder: tactical vans stop 24 m from the player (patrol 30 m) instead of 50-55 m, cover use stays on, and the native-police cleanup log is throttled to 15 s. The fleeing-suspect branch now also receives the John Wick flag, so it no longer sends a helicopter or uses the 18 s regroup there; the heavy van total cap rises to 24 (ordinary 16) so long CQB fights do not run dry, and the empty-car cleanup log is throttled to 30 s when no native officers were removed.
- Wanted stars raised by the player-attacks-officer rule are re-applied for a few polls when the game reads back 0 right after `SET_PLAYER_WANTED_LEVEL` (the stars had failed to stick and the calm guard pulled the game's cops off again); the failure is only logged after the retries.
- Lead handover no longer waits for the next wave to dismount: when every officer of a scene's lead is down and the only live units of that scene are still driving in (or redeploying) with crew in the car, the first of them takes over immediately and inherits the dead lead's scene (heat, waves, anchors, threats); arrival no longer overwrites an inherited scene, and a promoted unit that fails on the way passes the lead on instead of leaving the scene without one.

### Fixed

- Waypoint assault cars ramming walls and taking long to dismount: the straight-at-marker task is only issued when the car has reached the nearest road node or is already within 18 m of the marker (a car merely passing within 45 m is no longer sent off-road), and a waypoint car within 60 m that fails to get 2 m closer in 4 s stops there and sends the crew in on foot; the stopped-near-waypoint bail-out also triggers after 3 s instead of 7 s.
- Waypoint cars spawning on an overpass far from the scene and looping the ramps: a road node on another level (height difference beyond `LEVEL_M`) no longer counts as reachable by car, so such waypoints get officers on foot at the navmesh point (backup and NOOSE too); the same-level spawn search widens to 100-200 m before ever accepting another level, the survey log shows the off-level node height, and the spawn log shows the car's height when it differs from the site.
- John Wick heavy waves: a van still loading was counted as a dead heavy unit (empty crew table), making the director send an extra double wave at once; the heavy bonus now only applies once the fight already qualifies for heavy units, and wave numbers count dispatches instead of vans. The attack-offence log only prints when the wanted level is actually raised.
- Shrike phone UI taps feeling dead: the 911 and Shrike home tiles answer while a finished call screen is still showing (`sent` / `ended` reset to idle on tap), and the key debounce is per action instead of a global 0.12 s lockout, so a direction tap and a confirm right after no longer drops the confirm.

### Docs

- Updated README, UPGRADING, release notes and the mod description for 2.3.0 and VISE 1.0.0.

## 2.2.0 - Changes from 2.1.0

### Added

- Bystander suspect attribution: for a bad crash reported by a passer-by the other driver is named when there is evidence (that vehicle damaged the victim, or it was moving fast); for a carjacking, the driver who took the car. The victim's own car, police and the player are never named.
- The police arrest flow for wanted suspects (`wanted_poll`): officers drive after the suspect's car, get back into their own car if needed, order a stopped driver out, chase on foot and arrest with `TASK_ARREST_PED`; arrest / down / got away are logged and the scene winds down shortly after an arrest.
- Wanted suspects shared as `"wanted suspect"` leads: the pursuit code follows them by car, helicopter or boat with line of sight, and air and boat gunners never shoot them; a suspect who turns hostile becomes a normal threat.
- Two settings: `player_crash_exempt` (Settings -> Crash exempt, default on) skips the bystander report for a crash the player caused - no police, no EMS, nobody named - and `bystander_reports` (Settings -> Bystander 911, default on) turns every bystander report off (burning cars, carjackings, bad crashes, armed strangers, brawls) so only calls you make and the response director bring units out.
- Settings page reworked: paged 6 rows a page with a `PAGE x/y` counter, the selected row's detail in its own box, Reset all settings / About Shrike pinned below the list, and the new Crash exempt row. The Tank switch moved from Settings to the Beta tab (same `tank_support` key, still off by default); Settings stays 12 rows.
- `M.mark_suspect` added and `M.call_police` now returns the unit it sent.

### Changed

- Version comes from one place: `vise.mod.json` `version` at runtime, with the generated `about.luau` as fallback; `tools/sync_about.py` writes version and `meta` together and `core.luau` no longer hardcodes a version string.

### Fixed

- `dispatch.luau` calling `water_z` before its local declaration, which made the first 911 call fail with `attempt to call a nil value` and stopped `on_tick`.

### Docs

- Updated README, UPGRADING, 1.txt (mod platform description) and release notes for 2.2.0.

## 2.1.0 - Changes from 2.0.0

### Added

- Incident and scene system: multiple 911 calls and waypoint scenes in different areas run side by side with separate lead units, escalation pools, threat and alert lists and directors; a cleared scene redeploys its unit to another one.
- `director.luau`: pressure-based response sizing, heavy-wave pacing, regroup after a wipe, air and tank timing and chase support for fleeing suspects, replacing the fixed heat thresholds and the fixed unit pool.
- Coast Guard boats (`coast_guard`, BETA): water 911 calls and water waypoints, boat patrol circling and firing, dry-shore landing, spawn clearance, a driving-task fallback, and no K9 on boats.
- Suspect pursuit on foot, by car, by helicopter and by boat, with line of sight and last-known-spot tracking, and wider chase and engage ranges while the player is wanted.
- Waypoint reachability survey (fire, EMS and tow are not sent to roadless waypoints), height-aware arrival and anchors, spawn clearance for boats, dry-land landing and water-edge dismount.
- The BETA tab, the scene switcher, unit-list paging, the About page, the version footer, manifest-driven version (`vise.mod.version`) and the manifest `meta` block with `tools/sync_about.py` generating `about.luau`; `about.luau` and `director.luau` added and `coast_guard` added to `SETTINGS`.

### Changed

- Wanted guard reworked: police-ignore is only held while a game officer fights the player, and setting a wanted level clears it first; this fixed wanted levels being dropped and game police not responding.
- Medics and firefighters hurt or killed on scene now count as heavy pressure and raise the wanted level.

### Fixed

- K9 spawning in water and not following the handler: the dog is now brought out on dry ground beside the handler.
- Redeploy carrying pursuit and leg state (pursuit hold, relay counters, log flags) into the new scene.

### Docs

- Updated README, UPGRADING and release notes for 2.1.0.

## 2.0.0 - Changes from 1.0.0

### Added

- The Shrike panel (Status and Settings pages) with settings persisted through `vise.storage`.
- Map waypoint dispatch, waypoint assault, traversal of building interiors, the shared door pool and on-foot spawning for roadless waypoints.
- Automatic ambulance and fire dispatch, bystander-reported incidents, wanted punishment, K9 support and the optional `tank_support` setting.
- Microsoft Edge *Ava* neural voice lines replacing the 1.0.0 Piper clips, generated by `tools/make_voice.py` (edge-tts plus FFmpeg radio processing) and documented in the README.

### Changed

- Replaced the flat `scripts/shrike.luau` and `scripts/shrike/` install with a VISE one-folder package under `packages/shrike/`.
- Split the single script into 9 Luau modules and moved audio and images to `packages/shrike/assets/`.
- Removed `native_dispatch`: all units are Lua units within a fixed pool.

### Fixed

- Arrival (height-aware scene checks), stuck-unit recovery, building search performance and phone button handling.
- Updated background art, icon and README for the package layout.

## 1.0.0

- Initial public release: a 911 app and contact for GTA VI on VISE (Police / Fire / Ambulance / Tow Truck), area-based dispatch, active search, weighted escalation, tank and armed helicopter support, and a custom call screen.
