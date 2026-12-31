// Pack the extensions into the VISE mod package: build every bundle into
// `extensions/dist/<id>/`, then copy each built package into
// `packages/shrike/extensions/<id>/` — the folder the game (and
// shrike-preview) loads. A package is its manifest, its bundle, `assets/` and
// `README.md`; source files stay in `extensions/src/<id>/`.
//
// Usage: pnpm dist                       (into packages/shrike/extensions)
//        pnpm dist -- --out <dir>        (into another extensions folder)
import fs from "node:fs";
import path from "node:path";
import { buildAll, distRoot, extensionIds, root } from "./build.mjs";

const repo = path.resolve(root, "..");
const outFlag = process.argv.indexOf("--out");
const out =
	outFlag > 0
		? path.resolve(process.argv[outFlag + 1])
		: path.join(repo, "packages", "shrike", "extensions");

await buildAll();
let packed = 0;
for (const id of extensionIds()) {
	const built = path.join(distRoot, id);
	const manifest = JSON.parse(fs.readFileSync(path.join(built, "shrike.ext.json"), "utf8"));
	const dest = path.join(out, id);
	// Rebuild the target from scratch: a file that left the package (an old
	// bundle, a renamed entry) must not linger in the game's folder.
	fs.rmSync(dest, { recursive: true, force: true });
	fs.cpSync(built, dest, { recursive: true });
	const bytes = fs.statSync(path.join(dest, manifest.entry)).size;
	console.log(`${id} ${manifest.version} -> ${path.relative(repo, dest)} (${bytes} B)`);
	packed++;
}
console.log(`${packed} extension(s) packed into ${path.relative(repo, out)}`);
