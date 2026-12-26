-- About page data, generated from vise.mod.json by tools/sync_about.py.
-- VISE exposes only { id, name, version, entry } on vise.mod at runtime
-- and Luau has no file read, so this module carries the manifest
-- version and the custom "meta" block for the UI; edit vise.mod.json
-- and re-run the tool instead of editing this file by hand.
local A = {}
A.version = "2.4.0-Alpha"
A.author = "chencu5958"
A.license = "GPL-3.0"
A.source = "https://github.com/chencu5958/Shrike"
A.upstream = "https://github.com/keiranross/HelpMe"
A.tagline = "Emergency response overhaul for GTA VI on VISE"
A.note = "Fork of Help Me! by keiranross (GPL-3.0). Independent branch."
return A
