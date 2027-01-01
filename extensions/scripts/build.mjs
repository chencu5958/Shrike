// Build every extension under extensions/src/<id>/:
//   src/<id>/shrike.ext.json  manifest (id, version, entry, ...)
//   src/<id>/src/entry.ts(x)  TypeScript / TSX source
//   -> dist/<id>/<entry>      bundled JS, next to a copy of the manifest,
//                             `README.md` and `assets/`
//
// `extensions/src/` holds source only; everything a build produces goes to
// `extensions/dist/`, which pack.mjs copies into the game package
// (`packages/shrike/extensions/<id>/`). `dist/<id>/` is itself a complete
// extension package (Core only needs the manifest and the bundle).
//
// TSX is compiled with esbuild's classic transform: the JSX factory is `h`
// and the fragment is `Fragment`, both imported from `@shrike/ui`
// (`extensions/sdk/ui.ts`). There is no framework runtime: the kit is a
// few hundred lines that lay the tree out and emit `shrike.ui.*` ops.
//
// Usage: pnpm build   (or: node scripts/build.mjs)
import { build } from "esbuild";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
/** The extensions project root (this folder's parent). */
export const root = path.resolve(here, "..");
/** Where the extension sources live: `<root>/src/<id>/`. */
export const srcRoot = path.join(root, "src");
/** Where the build output goes: `<root>/dist/<id>/`. */
export const distRoot = path.join(root, "dist");
/** The Kestrel UI kit every extension imports as `@shrike/ui`. */
export const sdk = path.join(root, "sdk", "ui.ts");

/** The extension ids that have a manifest under `src/`, sorted. */
export function extensionIds() {
	return fs
		.readdirSync(srcRoot)
		.filter((id) => fs.existsSync(path.join(srcRoot, id, "shrike.ext.json")))
		.sort();
}

/** Bundle every `src/<id>/src/entry.ts(x)` into `dist/<id>/`. Returns how many. */
export async function buildAll() {
	fs.mkdirSync(distRoot, { recursive: true });
	let built = 0;
	for (const id of extensionIds()) {
		const dir = path.join(srcRoot, id);
		const manifest = JSON.parse(fs.readFileSync(path.join(dir, "shrike.ext.json"), "utf8"));
		const src = ["entry.tsx", "entry.ts"]
			.map((name) => path.join(dir, "src", name))
			.find((file) => fs.existsSync(file));
		if (!src) {
			console.warn(`${id}: no src/entry.ts(x) - skipped`);
			continue;
		}
		const dest = path.join(distRoot, id);
		// Rebuild the output folder from scratch: a file that left the
		// extension (an old bundle, a renamed entry) must not linger.
		fs.rmSync(dest, { recursive: true, force: true });
		fs.mkdirSync(dest, { recursive: true });
		const outfile = path.join(dest, manifest.entry);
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
			// A stylesheet is imported as its text (the CSS module, see
			// `src/shrike-911/src/theme/css.ts`).
			loader: { ".css": "text" },
			logLevel: "warning",
		});
		// The rest of the package: manifest, README and assets are not
		// compiled, they are copied next to the bundle.
		fs.copyFileSync(path.join(dir, "shrike.ext.json"), path.join(dest, "shrike.ext.json"));
		if (fs.existsSync(path.join(dir, "README.md"))) {
			fs.copyFileSync(path.join(dir, "README.md"), path.join(dest, "README.md"));
		}
		const assets = path.join(dir, "assets");
		if (fs.existsSync(assets)) fs.cpSync(assets, path.join(dest, "assets"), { recursive: true });
		const bytes = fs.statSync(outfile).size;
		console.log(`${id} ${manifest.version} -> ${path.relative(root, outfile)} (${bytes} B)`);
		built++;
	}
	return built;
}

// Run when invoked directly (`node scripts/build.mjs` / `pnpm build`); pack.mjs
// imports `buildAll` instead.
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	const count = await buildAll();
	console.log(`${count} extension bundle(s) built into ${path.relative(root, distRoot)}`);
}
