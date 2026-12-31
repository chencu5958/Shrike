// Rebuild the dev page's copy of the layout crate as wasm:
//   crates/shrike-core/src/dev/assets/shrike_layout.wasm
// (the dev server serves it at /shrike_layout.wasm, so the browser preview
// lays out with the same Taffy + font metrics as the game).
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
execFileSync("cargo", ["build", "-p", "shrike-layout", "--target", "wasm32-unknown-unknown", "--release"], {
	cwd: root,
	stdio: "inherit",
});
const built = path.join(root, "target/wasm32-unknown-unknown/release/shrike_layout.wasm");
const dest = path.join(root, "crates/shrike-core/src/dev/assets/shrike_layout.wasm");
fs.copyFileSync(built, dest);
console.log(`shrike_layout.wasm -> ${path.relative(root, dest)} (${fs.statSync(dest).size} B)`);
