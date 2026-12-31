<p align="center">
  <img src=".github/assets/banner.png" alt="Shrike — Beyond the Mod" width="100%">
</p>

<p align="center">
  <strong>Shrike — Beyond the Mod</strong><br>
  Write TS/TSX, ship in-game phone apps. .TSX → QuickJS → Kestrel UI → Phone APP.
</p>

<p align="center">
  <img alt="GTA VI 1.0.2.1" src="https://img.shields.io/badge/GTA%20VI-1.0.2.1-E81B2C?style=flat-square">
  <img alt="VISE 1.0.1+" src="https://img.shields.io/badge/VISE-1.0.1%2B-2160F0?style=flat-square">
  <img alt="Rust + TypeScript" src="https://img.shields.io/badge/Rust%20%2B-TypeScript-2b3240?style=flat-square">
  <img alt="Status" src="https://img.shields.io/badge/status-0.1.0%20(beta)-f5a80f?style=flat-square">
  <img alt="License: MPL-2.0" src="https://img.shields.io/badge/license-MPL--2.0-2b3240?style=flat-square">
  <img alt="GitHub stars" src="https://img.shields.io/github/stars/chencu5958/Shrike?style=flat-square&color=f5a80f">
</p>

**Shrike** is a runtime for GTA VI's phone: a Rust core, a TypeScript/TSX extension runtime and native SRK modules that turn the game's phone into a real app platform. Write an app in TS/TSX, bundle it, and it draws on the phone glass. The first-party app is **Shrike 911** — response scenes, the 911 call flow and 15 dispatch switches, driven by a native dispatch core.

## 🚧 Status

> **0.1.0** — the runtime. Core, the extension runtime, Kestrel UI, the SRK module loader, the preview tool and the dev server are in place; the phone apps (Shrike 911, Shrike Music, DOOM, …) run on them.
>
> **The 911 dispatch core is a decision model today.** Every switch drives the model (tiers, incidents, EMS/fire/tow/Coast Guard/tank/K9), but the game-side bridge — spawning real units and reading real positions through the host — is designed in [`DESIGN-911-host-bridge.md`](DESIGN-911-host-bridge.md) and not wired yet. Until it lands, the core's decisions show up in the app, not in the world.
>
> **Requires GTA VI 1.0.2.1 and VISE 1.2.5+.** Core registers a single tick and a single UI slot.

## ✨ Features

- 📱 **Phone apps in TS/TSX** — write an app against `@shrike/ui`, bundle it with esbuild, and it draws on the game's phone glass. **Kestrel UI Engine**: layout through Taffy with real font metrics, a software rasterizer (partial repaint, dirty boxes, fast paths for rounded shapes), a draw list, retained node trees, animations and a small component/store layer.
- 🧩 **Extensions** — one folder per app: a `shrike.ext.v1` manifest, a bundle, assets. Phone tiles, overlay drawing, input, storage (`plain` / `secure`), an app bus, network allowlists, audio and video layers, the game's language and world clock.
- 🔌 **SRK native modules** — C ABI DLLs loaded and audited by Core, permission-gated (`screen`, `input`, `tick`, `log`, `sound`). The 911 dispatch core and a DOOM port ship as modules; a module never hot-swaps, so a new DLL needs a restart.
- 🚨 **Shrike 911** — response / call / settings pages, five response tiers, 9 incident kinds (`shots`, `fire`, `injury`, `bystander`, `assault`, `crash`, `water`, `blocked`, `cleared`), 9 unit roles (patrol, SWAT, air, EMS, fire, K9, tow, boat, tank), wanted levels 0–5, scene resolution after 10 s of quiet. Chinese / English / Spanish UI, following the game language.
- 🎵 **Shrike Music** — charts, search, cover art, lyrics and a spectrum visualizer; bring your own source endpoint.
- 🎮 **DOOM** — doomgeneric running on the phone display.
- 🧪 **`shrike-preview`** — run the shipped package without the game: window mode for clicking through the phone, `--dump` for headless smoke frames.
- 🛠️ **Dev server** — `http://127.0.0.1:3927/`: live mirror of the phone display, tick / perf / flame chart, extension list, SSE events, taps and keys into the app.

## 📦 Install

**Requirements:** GTA VI **1.0.2.1** on PC and [VISE](https://github.com/letilav0/VISE) **1.0.1 or newer**.

1. Install VISE 1.0.1+ into your game folder (follow VISE's README).
2. Get the `shrike` package: download the release archive, or build it from source (see [Development](#-development)).
3. Unzip it into the VISE root so that `packages/shrike/vise.mod.json` exists:

   ```
   <VISE>/
     packages/
       shrike/
         vise.mod.json
         plugins/shrike_core.asi
         extensions/
         modules/
         textures/
   ```

4. Start the game. VISE loads the package at startup; the phone home gets the app tiles (**Shrike 911**, **Shrike Music**, **DOOM**, …), and `vise.log` shows the loaded extensions and SRK modules.

To uninstall, delete `packages/shrike/` (or move it to `packages/.disabled/shrike/`).

## 🎮 Using Shrike

### 🚨 Shrike 911

Open **Shrike 911** from the phone home. The app has three pages:

- **Response** — the two scenes (`Yourself` and `Waypoint`): response tier, shooter count, fire / injured / blocked / water chips, the unit list with live status (`enroute`, `onscene`, `searching`, `treating`, `fighting`, `towing`), and the dispatch card (send a patrol to yourself or to the map waypoint).
- **Call** — dial 911, pick **Police**, **Fire** or **EMS**, hang up. The call goes `idle → menu → sent → idle`; a sent call shows the unit, its ETA and when it has arrived.
- **Settings** — the 15 switches (below). Changes apply immediately and are saved.

The dispatch core is the native SRK module `shrike-911` (`shrike.srk["shrike-911"]`). When the module is not loaded (browser preview, a package without it) the app falls back to a built-in mock with the same rules.

### 🎮 Controls

- **Left / Right** — switch scenes on Response, switch tabs on the other pages.
- **Up / Down** — move the selection; the list scrolls to keep the focused row visible.
- **Enter / A** — confirm: dispatch, toggle, dial, choose, hang up.
- **Back / B** — close the app or the About sheet.

## 🧠 Dispatch core

The core (`modules/shrike-911/src/core.rs`) is a deterministic state machine. The app feeds it events and seconds; it answers with the whole state as JSON `{ clock, wanted, call, scenes, settings }`.

### 🎬 Scenes and tiers

Each scene (`self` = follows the player, `wp` = a fixed map waypoint) has a response tier derived from what is happening on it:

| Tier | Meaning |
|---|---|
| 0 | Standby — no units |
| 1 | Routine response — units on the way or on scene |
| 2 | Reinforcing — suspects are fleeing |
| 3 | Armed standoff — one gunman |
| 4 | Heavy escalation — two or more gunmen |

A scene at tier 3 gets a SWAT unit (plus a K9 when that switch is on); tier 4 adds an air unit. At the highest wanted level (5 stars) and with the tank switch on, a tank is sent — John Wick mode turns off air, K9 and tank and keeps foot units and SWAT waves.

### 📋 Incidents

| Kind | Effect |
|---|---|
| `shots` | Another gunman on the scene |
| `fire` | One more step of fire (up to 3) |
| `injury` | One more person waiting for a medic |
| `bystander` | A bystander calls 911 → patrol |
| `assault` | The player attacked an officer → wanted level +1 (with `wanted`) |
| `crash` | The player's crash → reported as a bystander call unless `exempt` |
| `water` | The scene is on water → the Coast Guard answers |
| `blocked` | A vehicle blocks the road → a tow truck is sent |
| `cleared` | The suspects are down → the scene goes quiet |

A scene resolves (units clear, tier back to 0) after 10 s with no shooters, nobody fleeing, no fire, nobody injured, nothing blocked and a unit on scene.

### 🚑 What each service does

- **EMS** — medics kneel beside the injured (`kneel`) and treat one person every 8 s; with `kneel` off they stand and nobody is treated.
- **Fire** — firefighters fight with hoses (`hose`) and/or the truck's water cannon (`cannon`); each contributes one step per 6 s (both on: two steps per round). With neither, the crew stands on scene and the fire stays.
- **Tow** — a tow truck hooks one blocking vehicle in 5 s once the scene is safe. On a hot scene (shooters or suspects fleeing) the hook fails and the truck retries; **Force tow** drags the vehicle away anyway.
- **Coast Guard** — a water scene gets a boat instead of a patrol, and a police call from water sends the boat.
- **Wanted** — each attack on an officer raises the wanted level by one (max 5); the caller's scene is at least as high as the wanted level calls for. The level clears when the scene resolves.

## ⚙️ Settings

All 15 switches live in the core (`SETTINGS` in `modules/shrike-911/src/core.rs`) and are toggled in the app's **Settings** page. Saved values win until **Reset all settings**.

| Key | UI label | Default | What it does |
| --- | --- | --- | --- |
| `wanted` | Wanted stars | on | Attacking officers raises the wanted level; wanted scenes get their own response. |
| `assault` | Waypoint assault | off | Units sent to the waypoint advance with weapons drawn and take down a gunman. |
| `exempt` | Crash exempt | on | Your own crash is not reported. |
| `bystander` | Bystander calls | on | Passers-by may call 911. |
| `kneel` | Medic kneel | on | Medics kneel beside the injured to treat them. |
| `hose` | Fire hose | on | Firefighters fight fires on foot with hoses. |
| `cannon` | Water cannon | off | The driver operates the truck's water cannon. |
| `k9` | K9 units | on | SWAT / NOOSE units bring a police dog. |
| `tow` | Tow contact | on | A tow truck is sent for blocking vehicles. |
| `tow_fixed` | Force tow | off | If the hook fails, the vehicle is towed away anyway. |
| `auto_ems` | Auto EMS | on | An ambulance is sent when someone is injured. |
| `auto_fire` | Auto fire | on | The fire department is sent when something burns. |
| `coast_guard` | Coast Guard | off | Water calls and water waypoints get a boat. |
| `tank` | Tank | off | The tank may be sent as a last resort at 5 wanted stars. |
| `john_wick` | John Wick mode | off | Foot units and SWAT waves only: no air, no K9, no tank. |

## ⚠️ Notes and limits

- **0.1.0 is a runtime release.** The game-side bridge for the 911 core (spawning real vehicles and officers, reading real positions) is designed but not implemented — see [`DESIGN-911-host-bridge.md`](DESIGN-911-host-bridge.md).
- **SRK modules are loaded once.** A module is audited (manifest, SHA-256, the `srk = id:sha` pin in `shrike.ini`) and never hot-swapped; a new DLL needs a restart. A module whose pin does not match is refused with an error toast.
- **One tick, one UI slot.** Core registers a single tick and a single UI entry with VISE; extensions run inside Core's own registry, never as one `.asi` per app.
- **Dev server is local only** (bound to `127.0.0.1`); set `SHRIKE_DEV_PORT=0` to turn it off, or another port to move it.
- **Only tested on GTA VI 1.0.2.1 with VISE 1.0.1+.**

## 🛠️ Development

### 📂 Repository layout

```
crates/
  shrike-core/      Rust core: engine, phone glass, rasterizer, layout, UI, storage, bus, dev server, SRK loader
  shrike-common/    shared helpers (JSON, …)
  shrike-layout/    layout crate (Taffy 0.9 + ab_glyph font metrics)
  shrike-preview/   run the shipped package without the game
  srk-abi/          the SRK C ABI (header + Rust spelling)
  uniapi/           the VISE plugin (shrike_core.asi): the only native boundary
extensions/
  sdk/              @shrike/ui and shrike.d.ts
  src/<id>/         TS / TSX sources, manifest, assets
  dist/             esbuild output (generated)
modules/
  shrike-911/       the 911 dispatch core (Rust cdylib)
  doom/             doomgeneric on the phone display
packages/shrike/    the package the game loads (extensions, modules, plugin, textures)
tools/              srk-pack, vise-sync, badapple
```

### 🧱 Build

Requirements: Rust (edition 2024), Node + pnpm.

```sh
cargo build --release                     # workspace: core, uniapi plugin, modules, preview

cd extensions
pnpm install
pnpm check                                # typecheck + sdk tests + build
pnpm dist                                 # build + copy into packages/shrike/extensions

cd ..
cargo srk-pack modules/shrike-911         # build the DLL, copy it into packages/shrike/modules/<id>/,
                                          # fill its srk.json sha256 and rewrite the pin in shrike.ini
```

### 🧪 Preview and debug

```sh
target/release/shrike-preview.exe                                   # window: click a tile, arrows/Enter drive the app
target/release/shrike-preview.exe --launch 5 --dump 20 --out frames  # headless: 20 PPM frames of tile 5
```

In game, the dev server is at `http://127.0.0.1:3927/` (or the port in `SHRIKE_DEV_PORT`): live phone display, perf and flame chart, extension list, taps and keys into the app.

### 📜 In `vise.log`

Core, extensions and modules log to `vise.log`; SRK module lines start with `srk: ` (loaded module, sha256, function calls, permission refusals), and the 911 app logs its actions (`shrike 911: dispatch …`, `shrike 911: setting …`).

## ❤️ Credits

Shrike grew out of the Shrike 911 mod and its upstream, [Help Me!](https://github.com/keiranross/HelpMe) by keiranross. DOOM runs on [doomgeneric](https://github.com/ozkl/doomgeneric). VISE by [letilav0](https://github.com/letilav0/VISE).

## ⭐ Support

If Shrike makes your phone worth opening, please **give the repository a star** — it helps other players find the project and keeps updates coming.

[![Star History Chart](https://api.star-history.com/svg?repos=chencu5958/Shrike&type=Date)](https://www.star-history.com/#chencu5958/Shrike&Date)

## 📄 License

Shrike is free software under the [Mozilla Public License 2.0](LICENSE).
