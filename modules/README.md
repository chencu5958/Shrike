# SRK modules

Native capabilities that are **not** Core: a game engine, a device, a radio.
Core (`crates/shrike-core`) knows none of them; it only loads, audits and
drives the module DLLs a package ships.

## Where a module lives

```
<package>/modules/<id>/srk.json     the manifest (policy Core trusts)
<package>/modules/<id>/<dll>        a 64-bit PE DLL with the SRK C ABI
```

`srk.json` (`shrike.srk.v1`):

| field | | |
|---|---|---|
| `id` | required | must equal the folder name; the JS namespace is `shrike.srk.<id>` |
| `name` | required | display name |
| `app` | required | the phone app whose screen owns the module's ticks |
| `permissions` | required | `screen`, `input`, `tick`, `log`, `sound` (see below) |
| `functions` | required | the functions exposed under `shrike.srk.<id>` |
| `dll` | required | a plain `.dll` file name in the same folder |
| `sha256` | optional | the DLL's 64 hex SHA-256; when present the DLL must match it |
| `version`, `author`, `repo`, `description` | optional | metadata: shown in the load log line (`srk: module doom loaded (srk_doom.dll, sha256 …, v0.1.0, by chencu5958)`), kept for tooling; `repo` must be an `http(s)://` URL |

Nothing is compiled into Core or into a host adapter: `uniapi` (the game) and
`shrike-preview` just call `Engine::load_extensions_dir`, which loads
`<package>/modules/` next to `<package>/extensions/` through
`Engine::load_srk_modules`. A module is never unloaded or hot-swapped — a
frame it presented may still be on screen — so a new DLL needs a restart.

## Writing a module

The ABI is C: `crates/srk-abi/srk_abi.h` is the complete definition (structs,
constants, the two exports `srk_module_query` and `srk_module_create`) and a
C or C++ module needs nothing else — no Rust crate, no toolchain beyond the
one that builds a DLL. `crates/srk-abi` is the Rust spelling of the same
structs, for Rust modules; `crates/srk-abi/tests/c_module.c` is a tiny C
module built against the header and driven from Rust, so the two sides are
checked against each other (sizes, offsets, every service).

```
crates/srk-abi/srk_abi.h      the C / C++ header
crates/srk-abi/src/lib.rs     the same ABI as Rust types (srk-abi crate)
```

## Packing: one command

```text
cargo srk-pack modules/doom                       # -> packages/shrike/modules/doom/
cargo srk-pack modules/doom --dest <pkg>/modules  # another package (a game install)
```

`cargo srk-pack` (alias for `tools/srk-pack`) does the whole pack step:

1. `cargo build -p srk-<id> --profile release` (override the crate with
   `--crate`, the profile with `--profile debug`);
2. copies `target/<profile>/<dll>` to `<dest>/<id>/<dll>`;
3. fills the `sha256` field of the module's template `srk.json` with the
   DLL's real hash and writes `<dest>/<id>/srk.json` — every other field
   (id, name, version, author, repo, description, permissions, functions)
   is written by hand in the template;
4. rewrites the package's `shrike.ini` so `srk = <id>:<hash prefix>` pins the
   new binary: a rebuild never leaves a stale pin behind.

## Trust: default deny

The package owner pins every DLL in the package's `shrike.ini`:

```ini
srk = doom:c459ab97d3f66af3
```

`<id>:<sha256 prefix>`, at least 16 hex digits, compared with the DLL's
actual hash. `cargo srk-pack` rewrites the line on every pack. A module that
is not pinned — or whose DLL no longer matches the pin — is refused with a
toast that names the exact line to paste.

The manifest's `sha256` is optional on top of that: without it the pin is the
only hash check; with it, Core also refuses a DLL that does not match the
manifest it sits next to.

## Audit (before Windows maps the DLL)

`crates/shrike-core/src/srk/`:

- `manifest.rs` — the manifest, the allowlist, the hash (`shrike_common::sha256`).
- `pe.rs` — the PE read by hand: a 64-bit PE32+ DLL, not .NET, no TLS
  callbacks, no writable-and-executable section, and no import (normal or
  delay-loaded) of an API a module has no business calling: process
  injection, input hooking, network, starting processes, loading other
  libraries (`LoadLibraryEx*`, `LdrLoadDll`), registry writes, deleting or
  moving files. An import table Core cannot read refuses the module too.
  (`LoadLibraryA/W`, `GetProcAddress`, `IsDebuggerPresent`, ... are imported
  by Rust's own standard library, so they are not on the list.)
- `dll.rs` — `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR |
  LOAD_LIBRARY_SEARCH_SYSTEM32` (only the module's own folder and System32 on
  the search path), `srk_module_query` (what the DLL says about itself must
  equal the manifest), `srk_module_create`.
- `ffi.rs` — the host table (`srk_abi::SrkHostApiV1`).

Any failure refuses the module: Core logs `srk: module <id> refused: <why>`
and raises an **error toast that stays at least 10 seconds**
(`REFUSAL_TOAST_SECONDS`).

**This is not a sandbox.** A DLL that passes runs in the game's own process
with the game's rights; the audit and the pinned hash raise the bar, they
cannot stop a determined DLL. Real isolation needs a separate process with
shared memory for frames, which is not implemented yet.

## Permissions (`SrkPermission`, `srk_abi::SRK_PERM_*`)

| permission | what it allows |
|---|---|
| `screen` | `present` a frame and `draw` it on the phone display (as a video layer: uploaded only when the pixels changed) |
| `input` | `held_keys` — the keys held down right now (Win32 VK codes) |
| `tick` | be ticked while its app's screen is the active one and the game's pause menu is closed |
| `log` | write lines to the log (prefixed `srk: <id>:`) |
| `sound` | the phone's audio: `sound_open(id, file)` (resolved like any asset), `sound_control` (pause / resume / toggle / stop / close), `sound_state` — e.g. a radio taking the phone's sound over |

Core refuses every service whose permission the module did not declare (and
the DLL must declare exactly what its manifest says). The refusal is logged
once per call: `srk: module <id>: <perm> permission refused (declared: [...])`.

## JavaScript side

Extensions only ever see `shrike.srk.<id>.<fn>` — exactly the functions the
manifest (and the DLL) declares, nothing else. A call is refused (and logged)
when the function is not one of the module's. With no modules loaded,
`shrike.srk` is `{}`.

## Modules

- `doom/` — Doom (doomgeneric) on the phone display: `start(file)`,
  `frame(x, y, w, h, alpha)`, `state()`. Permissions: `screen`, `input`,
  `tick`, `log`. `cargo srk-pack modules/doom` packs it. GPL: doomgeneric is
  GPL — shipping it means honoring the GPL for this component.
- `shrike-911/` — the Shrike 911 dispatch core: response scenes, units, the
  911 call state machine and the switch set, exposed under
  `shrike.srk["shrike-911"]`: `state()`, `dial()`, `choose(service)`,
  `hangup()`, `dispatch(target)`, `set(key, on)`, `reset()`,
  `advance(seconds)`. Every mutating call answers with the new state JSON
  `{ clock, call, scenes, settings }`. Permission: `log` — the phone app
  `shrike-911` draws the screen and drives the clock (`advance(1)` from its
  own tick), so a response keeps counting down while the app is not up;
  without the module the app falls back to a built-in mock of the same
  model. Written from scratch for Shrike-NextGen (clean-room: no code, data
  or tables from the GPL-3.0 Shrike 2.x Luau mod). `cargo srk-pack
  modules/shrike-911` packs it.
