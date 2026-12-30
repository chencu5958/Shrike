// Build every extension package under packages/shrike/extensions/<id>/:
//   <id>/shrike.ext.json  manifest (id, version, entry, ...)
//   <id>/src/entry.ts(x)  TypeScript / TSX source
//   -> <id>/<entry>       bundled JS loaded by Core
//
// TSX is compiled with esbuild's classic transform: the JSX factory is `h`
// and the fragment is `Fragment`, both imported from `@shrike/ui`
// (`packages/shrike/sdk/ui.ts`). There is no framework runtime: the kit is a
// few hundred lines that lay the tree out and emit `shrike.ui.*` ops.
//
// Usage: node build.mjs   (or: npm run build, from tools/ext-build)
import { build } from "esbuild";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../packages/shrike");
const sdk = path.join(root, "sdk", "ui.ts");

let built = 0;
for (const id of fs.readdirSync(path.join(root, "extensions")).sort()) {
	const dir = path.join(root, "extensions", id);
	const manifestPath = path.join(dir, "shrike.ext.json");
	if (!fs.existsSync(manifestPath)) continue;
	const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
	const src = ["entry.tsx", "entry.ts"]
		.map((name) => path.join(dir, "src", name))
		.find((file) => fs.existsSync(file));
	if (!src) {
		console.warn(`${id}: no src/entry.ts(x) - skipped`);
		continue;
	}
	const outfile = path.join(dir, manifest.entry);
	await build({
		entryPoints: [src],
		outfile,
		bundle: true,
		format: "iife",
		target: "es2020",
		jsx: "transform",
		jsxFactory: "h",
		jsxFragment: "Fragment",
		alias: { "@shrike/ui": sdk },
		logLevel: "warning",
	});
	const bytes = fs.statSync(outfile).size;
	console.log(`${id} ${manifest.version} -> ${path.relative(root, outfile)} (${bytes} B)`);
	built++;
}
console.log(`${built} extension bundle(s) built`);
