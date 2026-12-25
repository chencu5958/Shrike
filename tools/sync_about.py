#!/usr/bin/env python3
"""Generate packages/shrike/scripts/lib/about.luau from the custom "meta" block
in packages/shrike/vise.mod.json.

VISE ignores unknown manifest fields, and Luau cannot read package files at
runtime (vise.mod only exposes id/name/version/entry), so the About page data
is a generated module. Edit vise.mod.json -> meta, then run this script.

Usage:
    python tools/sync_about.py          # regenerate about.luau
    python tools/sync_about.py --check  # exit 1 if about.luau is out of date
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "packages" / "shrike" / "vise.mod.json"
TARGET = ROOT / "packages" / "shrike" / "scripts" / "lib" / "about.luau"

FIELDS = ("author", "license", "source", "upstream", "tagline", "note")


def lua_string(value: str) -> str:
    escaped = value.replace("\\", "\\\\").replace('"', '\\"')
    return f'"{escaped}"'


def render(data: dict) -> str:
    meta = data.get("meta", {})
    lines = [
        "-- About page data, generated from vise.mod.json by tools/sync_about.py.",
        "-- VISE exposes only { id, name, version, entry } on vise.mod at runtime",
        "-- and Luau has no file read, so this module carries the manifest",
        "-- version and the custom \"meta\" block for the UI; edit vise.mod.json",
        "-- and re-run the tool instead of editing this file by hand.",
        "local A = {}",
    ]
    version = data.get("version")
    if version is not None:
        lines.append(f"A.version = {lua_string(str(version))}")
    for key in FIELDS:
        value = meta.get(key)
        if value is not None:
            lines.append(f"A.{key} = {lua_string(str(value))}")
    lines.append("return A")
    return "\n".join(lines) + "\n"


def main() -> int:
    check = "--check" in sys.argv[1:]
    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    out = render(data)
    current = TARGET.read_text(encoding="utf-8") if TARGET.exists() else ""
    if check:
        if current != out:
            print("about.luau is out of date: run python tools/sync_about.py")
            return 1
        print("about.luau is in sync with vise.mod.json")
        return 0
    TARGET.write_text(out, encoding="utf-8", newline="\n")
    print(f"wrote {TARGET.relative_to(ROOT)} from {MANIFEST.relative_to(ROOT)} meta")
    return 0


if __name__ == "__main__":
    sys.exit(main())
