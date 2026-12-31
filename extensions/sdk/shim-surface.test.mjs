// API-surface parity test: the embedded shim (the one the game runs) and the
// dev shim (the harness the node tests load bundles into) must expose the
// same `shrike` surface. The behaviour tests (shim.test.mjs, ui.test.mjs,
// anim.test.mjs, components.test.mjs) catch semantic drift; this one catches
// a method that exists in only one of the two (the `ui.image` drift).
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, "../..");
const EMBEDDED = path.join(root, "crates/shrike-core/src/ext/shim.js");
const DEV = path.join(root, "crates/shrike-core/src/dev/assets/shim.js");

// Evaluate a shim in a fresh sandbox. Every `__shrike_*` global the shim
// mentions is stubbed: the surface is read without calling into Core.
function load(file) {
	const src = fs.readFileSync(file, "utf8");
	const sandbox = {
		console,
		JSON,
		Math,
		Date,
		Object,
		Array,
		String,
		Number,
		Boolean,
		Error,
		TypeError,
		RangeError,
		Symbol,
		Map,
		Set,
		Promise,
		parseInt,
		parseFloat,
		isNaN,
		isFinite,
		encodeURIComponent,
		decodeURIComponent,
		setTimeout,
		clearTimeout,
	};
	sandbox.globalThis = sandbox;
	for (const name of new Set(src.match(/__shrike_[A-Za-z0-9_]+/g) || [])) {
		sandbox[name] = () => (name === "__shrike_srk_modules" ? "[]" : "");
	}
	vm.createContext(sandbox);
	vm.runInContext(src, sandbox, { filename: file });
	return sandbox.shrike || sandbox.__shrike;
}

// `path()` / `path{}` / `path` for everything reachable from `shrike` up to
// two levels deep. Internal entry points (`_tick`, `_phoneTick`, ...) are
// Core's, not the extension API: skipped.
function surface(file) {
	const out = new Set();
	const walk = (obj, prefix, depth) => {
		if (depth > 2 || !obj || typeof obj !== "object") return;
		for (const key of Reflect.ownKeys(obj)) {
			if (typeof key !== "string" || key.startsWith("_")) continue;
			let value;
			try {
				value = obj[key];
			} catch (e) {
				out.add(prefix + key + " <throw>");
				continue;
			}
			if (typeof value === "function") out.add(prefix + key + "()");
			else if (value && typeof value === "object" && !Array.isArray(value)) {
				out.add(prefix + key + "{}");
				walk(value, prefix + key + ".", depth + 1);
			} else out.add(prefix + key);
		}
	};
	walk(load(file), "", 0);
	return [...out].sort();
}

test("the embedded shim and the dev shim expose the same shrike surface", () => {
	const embedded = surface(EMBEDDED);
	const dev = surface(DEV);
	assert.ok(embedded.includes("ui.rect()"), "the surface was read: " + embedded.length + " entries");
	assert.ok(embedded.includes("phone.audio()"));
	assert.deepEqual(embedded, dev);
});
