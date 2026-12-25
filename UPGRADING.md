# Upgrading Shrike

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
default until **Reset to defaults**).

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
| File edit to `core.luau` has no effect | A value saved from the Shrike Settings page overrides the file default. Use **Reset to defaults** in the app, or delete the `setting_*` entries from VISE storage. |
| Call screen missing | The held phone entity was not found; calls still work by sound (existing limitation). |

### Uninstall

Delete `packages/shrike/`, or move it to `packages/.disabled/shrike/`.
