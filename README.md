<p align="center">
  <img src=".github/shrike-title.svg" alt="Shrike" width="100%">
</p>

<p align="center">
  <b>Call 911 from the phone in GTA VI, and the police, the fire department or an ambulance come to you.</b>
</p>

<p align="center">
  <img alt="Fork of Help Me!" src="https://img.shields.io/badge/fork%20of-Help%20Me!-555?style=flat-square">
  <img alt="GTA VI 1.0.2.1" src="https://img.shields.io/badge/GTA%20VI-1.0.2.1-E81B2C?style=flat-square">
  <img alt="Built for VISE" src="https://img.shields.io/badge/built%20for-VISE-2160F0?style=flat-square">
  <img alt="Luau package" src="https://img.shields.io/badge/Luau-package-2b3240?style=flat-square">
  <img alt="License: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-2b3240?style=flat-square">
</p>

---

> **Fork note:** Shrike is a fork of
> [Help Me! by keiranross](https://github.com/keiranross/HelpMe) (GPL-3.0),
> heavily reworked for faster dispatch, area-based spawn distance, per-scene
> incidents with a response director (patrol cars, backup, SWAT, NOOSE,
> helicopter and tank sized to the fight), waypoint dispatch and assault,
> active searching (including enterable buildings and a handover when the lead
> unit is wiped out), suspect pursuit on foot, in cars, by air and on water,
> bystander reports with suspect arrest for bad crashes and carjackings, a
> player crash exemption switch, automatic ambulance/fire support, Coast Guard
> boats (BETA) and a self-drawn phone UI. It is an independent branch and does
> not track the upstream project.

A **911** app sits on your phone's home screen. Open it and an operator
answers: pick **Police**, **Fire** or **Ambulance** on the call screen.
(The **911** contact in Contacts opens the same call screen.)
A unit drives to you with its lights and siren on, its crew gets out, and they
deal with whatever is going on around you. When there's nothing left to do,
they leave.

A **Shrike** app on the same phone opens the response panel with three tabs:
**Status**, **Settings** and **Beta**. Status shows one scene at a time (its
label `YOU` or `WP <distance>`, the director's response tier as five blocks,
the shooter count, a paged list of that scene's units and the dispatch card).
Settings holds the toggles below (saved with `vise.storage`), paged 6 rows a
page with a `PAGE 1/2` counter, plus **Reset all settings** and **About
Shrike** pinned below the list. Beta holds experimental features that can
misbehave (currently Coast Guard). The version is shown at the bottom of the
panel.

Controls: Left/Right (D-pad) switches scenes on Status and tabs on the other
pages; Up/Down pages the unit list, pages the Settings list or moves the
selection; Enter/A dispatches, toggles or opens About; R/B closes the panel (or
returns from About).

Both the panel and the 911 call screen use `packages/shrike/assets/bg-shrike.jpg`
(or `bg-shrike.png`) as their background. Replace that file to change it: either
format works, the name must stay `bg-shrike`, and VISE loads pictures up to
2048 px a side. The picture is drawn edge to edge, so make it portrait like the
phone screen (the shipped file is 768 x 1344; 1080 x 1920 also works) -
a landscape picture gets stretched. Without the file the plain dark panel is
used.

A **Tow Truck** contact in Contacts sends a tow truck for your car, or for
the nearest wreck.

It's a Luau one-folder package for [VISE](https://github.com/letilav0/VISE): the
entry script and modules live under `packages/shrike/scripts/`, with the
operator's voice and phone sounds in `packages/shrike/assets/`.

## Install

You need GTA VI **1.0.2.1** on PC and
[VISE](https://github.com/letilav0/VISE) **v1.0.0** or newer (developed and
tested against **v1.0.0**). 2.3.0 uses VISE 1.0.0's built-in natives
(`VISE::_LAW_*`, `VISE::_WEAPON_INFO_*`, `VISE::_DOOR_*`) and does not support
older VISE builds.

1. Install VISE 1.0.0 into your game folder by following its README.
2. Download the latest `Shrike-*.zip` from this repository's releases and
   place its `shrike` folder inside VISE's `packages` folder (beside
   `scripts/`), so that `packages/shrike/vise.mod.json` sits inside the
   package root.
3. Start the game. VISE discovers packages at startup.

### Upgrading from 2.2.0

2.3.0 keeps the same one-folder package layout and settings, but requires
**VISE 1.0.0 or newer** (no longer 0.9.x):

1. Update VISE to 1.0.0 or newer, then close the game.
2. Replace `packages/shrike/` with the `shrike` folder from
   `Shrike-2.3.0.zip` (delete the old folder first, or unzip over it).
3. Start the game. `vise.log` should show `shrike: loaded, version 2.3.0` and
   the panel footer should read `v2.3.0`.

No setting was added, renamed or removed. Under the hood 2.3.0 uses VISE 1.0.0
law introspection (real wanted level, score and pursuers), verified weapon info
fields (modded/new weapons classified by group) and the guarded world door
table (no object scanning).

### Upgrading from 2.1.0

2.2.0 kept the one-folder package layout. Since 2.3.0 needs VISE 1.0.0, update
VISE first, then replace `packages/shrike/` with `Shrike-2.3.0.zip`. Saved
settings carry over; `bystander_reports` (**Bystander 911**, default on) and
`player_crash_exempt` (**Crash exempt**, default on) are added; the Settings
page is paged (6 rows a page, 2 pages) and the tank moved to the **Beta** tab.

### Upgrading from 2.0.0

Update VISE to 1.0.0 or newer, then replace `packages/shrike/` with
`Shrike-2.3.0.zip`. Saved settings carry over. Settings added since 2.0.0:
`coast_guard` (**Beta** tab), `bystander_reports` (**Bystander 911**) and
`player_crash_exempt` (**Crash exempt**), all on by default. No setting was
renamed or removed; **Reset all settings** also resets the BETA options. The
tank moved to the **Beta** tab.

### Upgrading from 1.0.0

1.0.0 was two loose items in `scripts/`; 2.0.0 and later are packages under
`packages/`. Leaving the old files in place loads a second copy of the mod.

1. Update VISE to 1.0.0 or newer, then close the game.
2. Delete `scripts/shrike.luau` and `scripts/shrike/` from the VISE install.
3. Unzip `Shrike-2.3.0.zip` into the VISE root so `packages/shrike/vise.mod.json`
   exists, and start the game.
4. Re-apply your settings: edits in the old `SETTINGS` block at the top of
   `scripts/shrike.luau` are not migrated. Use the **Settings** page in the new
   **Shrike** phone app, or edit `SETTINGS` in
   `packages/shrike/scripts/lib/core.luau`.

Settings that are new or changed since 1.0.0: `tank_support` is off by default
(and lives on the **Beta** tab), `k9_support`, `distraction_assault`,
`coast_guard`, `bystander_reports` and `player_crash_exempt` are on by
default, `native_dispatch` is removed, and `auto_ambulance`,
`auto_fire_department` and `wanted_punishment` are added (all on by default).

### Upgrading from Help Me!

Delete `scripts/helpme.luau` and `scripts/helpme/` before installing 2.3.0, so
Help Me! and Shrike do not load together.

Full steps, path map, settings table, rollback and troubleshooting:
[UPGRADING.md](UPGRADING.md).

To take it out again, delete the `packages/shrike` folder (or move it to
`packages/.disabled/shrike`).

## Making a call

1. Open the **911** app (or call the **911** contact). You hear it ring and the
   operator picks up.
2. Choose **Police**, **Fire** or **Ambulance** on the call screen. The
   operator tells you help is on the way.
3. The line under **911** keeps you posted: on the way, on scene, what the crew
   is doing, and when they leave.

The unit sets off at once from a road out of sight and drives to you Code 3.
It starts further out the further you are from the city: about 80 m in Vice
City, Vice Beach and Vice-Dale, about 110 m in the towns, and about 140 m out
in the countryside. You can call the same service again 60 seconds after your
last call, even if the first unit is still out: a second unit comes, and the
first one finishes its job.

### Waypoint distraction

**Enter / A** on the **STATUS** page sends police to you. While a map waypoint
is set, pressing it first opens a target picker: **Your location** (selected by
default) or **Map waypoint**, shown with its distance and direction from you
(e.g. `240 m NE`). Picking the waypoint anchors a police response there instead
of on you. Its spawn, drive, scan, building search and retreat check are all
anchored to the waypoint, so walking away does not pull the officers off it.
With the Waypoint assault setting on (default), they get out with weapons drawn
and sweep 60 m around the waypoint plus 25 m around each officer (so they also
see people inside a building they have entered). They go straight into combat
(no hands-up warning) with anyone there who is not police - the assault clears
the area - and otherwise with anyone who is armed or has a weapon in hand, in a
gang/security relationship group, hostile to you or to the police (Shrike's
officers run in the game's COP relationship group), or already shooting or
fighting; they then escalate through the normal backup / SWAT / NOOSE chain.
With the setting off, only the armed/gang/hostile checks flag targets. When the waypoint is off
the road network (a yard, a gate, a courtyard), the car drives straight at the
opening once it is close instead of following the map route to a node on the
other side of a wall; a non-police ped seen aiming a weapon at the waypoint
counts as a target too. Targets inside a building are reached with the game's
own navigation (TASK_GO_TO_COORD_ANY_MEANS to the target's 3D position - the
engine handles doors, gates and stairs), and the fight task takes over once the
officer is close; if an officer still cannot get into a fight, it falls back to
the search pass (interior spots, doorways). Regular doors are still handled by
a shared door pool (a couple of object checks per script tick, unlocks and opens
closed doors); doors it does not recognise (e.g. sliding track gates) are left
to the engine's navigation. In assault mode the waypoint call also puts a shared alert (a disturbance
in progress at the waypoint) into the alert queue every police unit reads, so
anyone near the waypoint is put into the shared hot list at once - not only
after a fight starts; the alert stays fresh while the assault crew is there and
expires 30 s after it is gone. Status rows mark waypoint units with `WP` and show where a unit is going
(`to WP` / `to you`), and the dispatch card says why a press was refused (for
example how many seconds remain on the 60-second rule). A waypoint unit's car
drives to the nearest road to the waypoint (up to 280 m away) and the crew
walks in from there, instead of driving off the road at the waypoint. If the
car gets blocked on the way (a gate, a fence, a jam) they get out and walk the
rest; the crew is kept walking to the waypoint before the search clock starts,
so a long walk never sends them away early. A wedged car gets out and moves on
foot once it has been stuck for a while (6 s without moving 3 m). A waypoint
with no road within reach (farther than
160 m from a road node, or farther than a unit can spawn from) still gets
officers: they are spawned on foot at the waypoint itself, with no patrol car,
and search and fight there like any other waypoint unit. The target picker
marks such a waypoint `no road, go on foot`, the dispatch card shows
`(on foot)` and the dispatch note says `on foot`. Switching
between a normal call and a waypoint distraction is allowed immediately;
repeating the same kind is still limited by the 60-second rule.

## Scenes and the response director

Every call is a **scene** (an incident): a 911 call to you, or a waypoint
distraction at a fixed map point. Scenes in different areas run side by side:
each has its own lead unit, escalation pool, threat and alert lists and its own
director, so a fight at a waypoint does not pull the officers dealing with you
off you (or the other way round). The Status page shows one scene at a time
(`1/2 YOU`, `2/2 WP 240 m NE`); Left/Right switches. When a scene is cleared,
its police crew drives over to help another scene that still has a live fight
instead of leaving at once.

A **response director** replaces the old fixed heat thresholds. On every poll
the scene's lead reads how heavy the fight is - live shooters, their weapons,
officers hurt or down, medics or firefighters hurt or down, and the old heat
value - into a smoothed pressure, and decides what the scene actually gets:

- patrol cars: at least 2, one per 2 shooters, up to 8; replacements arrive
  20 s apart;
- heavy vans (SWAT/NOOSE): only with 3+ shooters or SWAT pressure, one per 6
  shooters, at most 6 at once and 16 for the whole scene; NOOSE instead of SWAT
  for a big group (8+ shooters), NOOSE pressure or a rifle-heavy group;
- helicopters: one per 10 shooters, at most 3, only after a heavy wave;
- the tank (if enabled): only at the highest pressure after a heavy wave;
- ground vehicles on one scene are capped at 12.

If the officers on scene are wiped out while the fight is still on, the
director holds the next wave for 18 s so it goes in together instead of
trickling in. If the shooters are gone but suspects are fleeing, it keeps the
chase alive: one helicopter to track them from the air when none is up, or one
patrol car when fewer than two ground units remain. The Status page shows the
director's tier as five blocks: `QUIET`, `PATROL`, `BACKUP`, `SWAT`, `NOOSE`,
`ALL IN`.

## Who comes

- **Police**: the police of the area you're in, in their own cars and
  uniforms: Vice City, Vice Beach, Key Lento, Ambrosia, the sheriffs and so on.
  They go after anyone attacking or shooting at you or at them, and the
  attackers turn on the officers. They never come after you unless you are
  wanted and attacking them. With no one to fight they fan out and search the
  area around you, sending some officers into enterable buildings nearby; after
  a fight they search around where the attackers were last seen, and only leave
  when a minute of searching turns up nothing. When there is a fight, spare
  officers still search buildings around you while the rest keep the attackers
  pinned. Escalation is run by the director above (patrol cars, SWAT/NOOSE
  vans, armed helicopters and the optional tank), within a strict pool. Patrol
  cars stop 45-60 m out and the crew walks in; rescue crews stage outside
  before moving in. Game-spawned police stay entirely under the game's own AI.
  If the lead unit is wiped out, the next police unit on scene takes over.
  When officers on a police call are hurt or down, an ambulance is called
  automatically; when officers, their cars or something nearby is on fire, the
  fire department comes automatically (both can be switched off in Settings).
- **Pursuit and wanted**: if a suspect runs, officers give chase only with line
  of sight (or a fresh last-known spot) - on foot, back into their car and
  driving after them, by helicopter from the air, or by Coast Guard boat on
  water. When you have wanted stars and have attacked officers, they keep
  chasing and fighting you while the stars remain (chase range widens to 70 m,
  engage range to 75 m) and stand down once the wanted level clears. The
  wanted guard that keeps the game's police from reacting without a star is
  held only while a game police officer is actually fighting you; setting
  wanted stars clears the ignore flag first, so the game's police respond
  again. Hurt or dead medics and firefighters count as heavy pressure and
  raise the wanted level just like attacking officers.
- **Bystander reports** (Settings: **Bystander 911**, on by default): when
  nothing else is going on near you, a passer-by reports a burning car (fire
  department), an NPC-on-NPC carjacking (police), a bad crash with a dead or
  badly hurt civilian beside a car (police + EMS), an armed stranger on the
  street (police) or an unarmed passer-by beating you up (police). Turn
  **Bystander 911** off to stop all of these so only calls you make bring units
  out. For a bad crash the other
  driver is named as the suspect when the game shows that vehicle damaged the
  victim or it was moving fast; for a carjacking it is the driver who took the
  car. The victim's own car, police and the player are never named. Officers
  move in and try to arrest the suspect - driving after their car, ordering a
  stopped driver out, or running them down on foot - while the normal pursuit
  code follows them by car, helicopter or boat (with line of sight, never
  shooting a wanted suspect); once they are cuffed the scene winds down. With
  **Crash exempt** on (default), a crash caused by your own vehicle is not
  reported at all, so reckless driving does not bring the police to you.
- **K9**: SWAT/NOOSE units are joined by a scripted police dog (Settings: K9
  unit). It is brought out on dry ground beside the handler, follows the
  handler, and charges live threats near them; boats never carry a dog.
- **Fire**: the area's firefighters in their fire engine. They walk up to each
  fire around you (burning cars and people too) and hose it down until it's
  out.
- **Ambulance**: EMTs, who treat you first if you're hurt, then officers and
  civilians nearby (armed suspects are skipped). While shots are still being
  fired or police are fighting within 50 m, the ambulance/car stages outside
  (up to about 105 m out) and moves in once the scene is safe or after a
  120-second timeout. They kneel by each patient while they work; people who
  are down are revived, the dead are pronounced dead.

Fire and ambulance crews leave after a short while if there's nothing to deal
with; police search for about a minute first. They also leave once it's quiet,
if you go far away, or after four minutes.

## Coast Guard (BETA)

Coast Guard boats live on the **Beta** tab alongside the optional tank: they
have their own switch, `coast_guard` (on by default, marked experimental), on
the **Beta** tab of the Shrike panel. Turn it off if a boat misbehaves.

- A 911 police call made while you are in or beside the water, and a waypoint
  on water or on an island / far bank, sends a Coast Guard boat with two
  officers instead of a patrol car.
- The boat spawns at a random clear ring 25-260 m out (keeping 28 m clear of
  other units), drives to the anchor, circles it to patrol while firing from
  the boat at hostiles within 45 m, and puts the crew ashore on dry ground
  only; the scene anchor moves to the landing point so the crew does not walk
  back toward the water.
- With the switch off, a 911 call from the water falls back to a normal patrol
  car and a water waypoint is refused with a log line instead of dropping
  officers into the sea.
- No K9 on boats. The director never sends boats; they are only chosen for
  water calls and water waypoints.
- Boat driving uses `TASK::TASK_BOAT_MISSION` (mission type 4, GoTo) and falls
  back to the VISE-tested `TASK::TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT` if the
  boat has not moved after 3 s (the log line says which task is driving).

## Calling a tow truck

Open **Contacts** and call **Tow Truck**. A tow truck comes for your car (the
last one you drove, if it's near) or, if it isn't, for the nearest wreck. It
pulls up in front of the car, the driver hooks it up, and the car is towed
away to the impound lot. Get out of the car first: the truck waits a minute
for you. The game's tow hook picks the car up; for the drive the car is
carried fixed behind the truck, so it can't drop off on the way. If the hook
won't take the car at all, it goes straight on behind the truck.

## Settings

The defaults are at the top of `packages/shrike/scripts/lib/core.luau` (the
`SETTINGS` block). Change a value there and save the file: VISE reloads the
package at once. The **Shrike** app's **Settings** page toggles the same
options at runtime and saves them (`vise.storage`); a saved value wins over
the file default until **Reset all settings** (which resets every option,
including the BETA ones). Experimental options live on the **Beta** tab.

- `medics_kneel`: medics kneel by the people they treat.
- `firefighters_hose`: firefighters walk up to each fire and hose it down
  (`false`: the fires near you just go out once they're there).
- `firetruck_cannon`: the fire engine's driver stays in the truck and aims its
  water cannon at the fire while his partner hoses it (`false`: both hose on
  foot).
- `tow_truck`: the Tow Truck contact.
- `tow_fixed_fallback`: the car is carried fixed behind the truck for the
  drive, and when the hook won't take it (`false`: the hook only; if it won't
  take the car, the truck leaves without it).
- `native_dispatch` was removed: pure 911 calls always made the game's LAW
  spawn call refuse, so all Shrike units are Lua units now.
- `bystander_reports`: passers-by call 911 on their own when they see a
  burning car, carjacking, bad crash, armed stranger or a brawl near you. On by
  default; shown as **Bystander 911** in Settings. Off: only calls you make
  (and the response director) bring units out.
- `auto_ambulance`: automatically send an ambulance when an officer on a
  police call is hurt or down (once, and again if the ambulance leaves while
  someone is still hurt).
- `auto_fire_department`: automatically send the fire department when an
  officer, a police car, you, or something within 35 m burns during a police
  call.
- `wanted_punishment`: give the player wanted stars when they ram, punch or
  shoot officers called through 911 (1 star for a vehicle hit, 2 for an
  attack), or when they kill or badly hurt medics/firefighters on scene
  (2-3 stars, counted as heavy pressure by the director). The game's own
  wanted escalation is never suppressed; while the player is wanted and has
  attacked officers, Lua officers keep chasing (chase range 70 m, engage range
  75 m) and stand down once the wanted level clears. Setting wanted stars
  clears the police-ignore flag first so the game's police respond too. This
  option only controls the stars; the game handles the wanted response itself.
- `tank_support`: allow the tank as an optional last resort at the highest
  director pressure, after a heavy wave. Off by default; shown on the **Beta**
  tab.
- `k9_support`: SWAT/NOOSE units are joined by a scripted K9 dog, brought out
  on dry ground beside the handler; it follows the handler and charges live
  threats near them. On by default.
- `distraction_assault`: waypoint police get out with weapons drawn and sweep
  the area hot (60 m around the waypoint plus everyone near each officer)
  instead of only searching and reacting (`false`: weapons stay holstered
  until someone armed or hostile is found). On by default.
- `player_crash_exempt`: a bad crash caused by your own vehicle is not reported
  by bystanders (no police, no EMS, nobody named). On by default. With it off,
  the crash is reported like any other; you are still never named as the
  suspect, and the game's own wanted rules decide your stars.
- `coast_guard` (BETA): Coast Guard boats for water calls and water waypoints,
  patrolling and landing on dry ground. On by default; shown on the **Beta**
  tab.

The Settings page in the Shrike app shows these as: Medic kneel, Fire hose,
Water cannon, Tow contact, Fixed tow, Bystander 911, Auto EMS, Auto fire,
Wanted stars, Waypoint assault, Crash exempt and K9 unit (6 rows a page, 2
pages), plus **Reset all settings** and **About Shrike** pinned below the list.
The Beta tab shows: Coast Guard and Tank.

## Version, manifest and About

The version comes from `packages/shrike/vise.mod.json` (`version`, currently
`2.3.0`): `core.luau` reads `vise.mod.version` at runtime (falling back to the
generated `about.luau`), and the panel footer, startup log and About page all
follow it. The manifest also carries a custom `meta` block (`author`,
`license`, `source`, `upstream`, `tagline`, `note`); VISE ignores unknown
manifest fields, and Luau cannot read package files at runtime, so both the
version and the meta block are generated into
`packages/shrike/scripts/lib/about.luau` by `tools/sync_about.py`:

    python tools/sync_about.py          # regenerate about.luau from meta
    python tools/sync_about.py --check  # exit 1 if about.luau is stale

Edit `vise.mod.json` and re-run the tool; do not edit `about.luau` by hand.
The About page (Settings -> **About Shrike**) shows version, author, license,
source and upstream, plus a note on the fork. The links are display-only: the
phone panel cannot open a browser.

## Notes and limits

- Jamming traffic: Shrike never deletes ambient world vehicles (their
  `DELETE_VEHICLE` crashes the game). Only the script-created Shrike car and
  crew are removed when a unit finishes, after clearing the occupants. A unit
  that cannot move gets out and walks the rest of the way instead. A car only
  counts as on scene at the scene's own height: one on an overpass above (or
  in a tunnel below) keeps routing instead of stopping overhead. Long drives
  relay in 120 m road hops; a relay point with no road near it uses the
  terrain height there, and after three roadless legs in a row the driver aims
  straight at the target's road instead of hopping between the same bank
  points.
- SWAT/NOOSE advance by bounds (half the team moves while aiming, the other
  half engages); there are no standard CQB nodes to script from.
- Tank and helicopter are script-driven with the game's own `TASK_*` natives;
  they cannot be enrolled in the LAW AI without a C++ hook into the game's
  dispatch internals. The tank is off by default and controlled by the Tank
  support setting.
- Scenes in different areas are separate incidents with their own lead, pool
  and director; the director budgets at most 12 ground vehicles per scene (the
  game refuses new cars near a full pool), and it never sends boats.
- Coast Guard is BETA: boat driving relies on `TASK_BOAT_MISSION` (mission
  type 4) with a fallback to `TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT`; on narrow
  rivers, piers and under bridges it can still misbehave. Turn it off on the
  Beta tab if it does.
- A waypoint on water is only served by Coast Guard (when the BETA switch is
  on); a roadless dry waypoint gets police on foot, while fire, EMS and tow
  are not sent when no road is within reach.

## Voice lines

The operator's clips (`answer`, `police`, `fire`, `ems`, `tow`, `busy` and
`bye` in `packages/shrike/assets/`) are made by
[`tools/make_voice.py`](tools/make_voice.py):

1. [edge-tts](https://github.com/rany2/edge-tts) speaks each line with
   Microsoft Edge's *Ava* neural voice (`en-US-AvaMultilingualNeural`, rate
   `+10%`, pitch `-2Hz`).
2. FFmpeg narrows the speech to a phone/radio band (320-3200 Hz), compresses
   it, and puts a 1000 Hz Quindar beep at the start.
3. Each clip is written as 48 kHz mono Opus at 32 kbit/s.

The voice, rate, pitch and every line's words are constants at the top of the
script. To regenerate the clips:

    pip install edge-tts imageio-ffmpeg
    python tools/make_voice.py

FFmpeg comes from `PATH`, or from `imageio-ffmpeg` when it isn't installed. The
ring, pick-up and hang-up sounds are not speech and are left as they are.

## In `vise.log`

Lines start with `shrike: `: each call, the unit that was sent and where it
came from, what kind of place you called from and how far out it started,
when it arrived, what the crew did (threats, backup, SWAT, fires, patients,
the tow), and when and why it left. The director logs its decisions
(`director: ...` - waves, regroup after a wipe, air/patrol sent after fleeing
suspects), cross-scene redeploys are logged, Coast Guard logs boat spawns,
patrols, landings and which driving task moved the boat, and setting changes
are logged with their saved value.

## Credits

Shrike is based on [Help Me!](https://github.com/keiranross/HelpMe) by
keiranross (GPL-3.0), with dispatch, response, director, scene system,
escalation, bystander reports and call-screen changes by the Shrike fork.

The operator's voice is Microsoft Edge's *Ava* neural voice
(`en-US-AvaMultilingualNeural`) through
[edge-tts](https://github.com/rany2/edge-tts). See
[Voice lines](#voice-lines) for how the clips are made and regenerated.

## License

Shrike is free software under the [GNU General Public License v3.0](LICENSE),
inherited from Help Me!.
