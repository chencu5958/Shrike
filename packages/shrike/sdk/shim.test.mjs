// Smoke test for the dev server's browser shim: load shim.js + the shipped
// extension bundles in Node, tick, and check the ops the page would draw.
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const shim = fs.readFileSync(path.join(here, "../../../crates/shrike-core/src/dev_assets/shim.js"), "utf8");
const phone = fs.readFileSync(path.join(here, "../extensions/phone/phone.js"), "utf8");
const phoneTest = fs.readFileSync(path.join(here, "../extensions/phone-test/phone-test.js"), "utf8");
const layoutWasm = fs.readFileSync(
	path.join(here, "../../../crates/shrike-core/src/dev_assets/shrike_layout.wasm"),
);

// The browser shim (shim.js) + the layout wasm + the bundles, in a fresh global.
function boot(...bundles) {
	new Function(shim)();
	globalThis.__shrikeWasm(new WebAssembly.Instance(new WebAssembly.Module(layoutWasm), {}).exports);
	for (const src of bundles) new Function(src)();
	return globalThis.__shrike;
}

test("browser shim runs the shipped phone bundle and records draw ops", () => {
	const S = boot(phone);
	S.open = true;
	S.vw = 1920;
	S.vh = 1080;
	// Tapping the "Shrike Core (TS)" tile launches the app once.
	S.taps["shrike_core"] = 1;
	globalThis.__shrikeTick(0.016);
	assert.equal(S.apps.length, 1, "the app registered its tile");
	assert.equal(S.apps[0].id, "shrike_core");
	assert.equal(S.apps[0].label, "Shrike Core (TS)");
	const ops = S.glass;
	assert.ok(ops.some((o) => o.op === "rect"), "expected a rect op");
	assert.ok(
		ops.some((o) => o.op === "text" && o.text === "Hello World"),
		"expected the Hello World text",
	);
	assert.ok(
		ops.some((o) => o.op === "text" && o.text === "Shrike Core (TS)"),
		"expected the header on one line",
	);
	assert.equal(S.toasts.length, 1, "opening fires the test toast once");
	assert.equal(S.toasts[0].text, "Test toast from the phone app");
	// The screen is the phone display, not the overlay (the overlay only
	// carries the toast).
	assert.ok(
		!S.ops.some((o) => o.op === "rect" && o.w === 690),
		"the screen is not drawn on the overlay",
	);
	assert.ok(
		!S.ops.some((o) => o.op === "text" && o.text === "Hello World"),
		"the screen text is not drawn on the overlay",
	);
	const bg = ops.find((o) => o.op === "rect");
	assert.equal(bg.x, 0);
	assert.equal(bg.y, 0);
	assert.equal(bg.w, 690);
	assert.equal(bg.h, 1206);
});

// What the old atlas-sprite path would have spent on these ops (Shrike's
// fallback renderer): rounded rect 6, plain rect 1, outline 4, line 1,
// gradient 1, one sprite per non-space glyph.
function spriteEquivalents(ops) {
	let n = 0;
	for (const o of ops) {
		if (o.op === "rect") n += o.rad >= 1 ? 6 : 1;
		else if (o.op === "outline") n += 4;
		else if (o.op === "line" || o.op === "gradient") n += 1;
		else if (o.op === "text") n += String(o.text).replace(/ /g, "").length;
	}
	return n;
}

test("browser shim: phone-test draws its screen on the phone display only while the app is open", () => {
	const S = boot(phoneTest);
	S.vw = 1920;
	S.vh = 1080;
	S.open = false;
	globalThis.__shrikeTick(0.016);
	assert.equal(S.glass.length, 0, "closed phone draws nothing");
	assert.equal(S.apps.length, 1, "the phone-test tile is registered");
	assert.equal(S.apps[0].id, "phone-test");
	assert.equal(S.apps[0].label, "Phone Test (TS)");

	// Tap the tile with the phone open: the app opens on the sprite stress page.
	S.open = true;
	S.taps["phone-test"] = 1;
	globalThis.__shrikeTick(0.016);
	const bg = S.glass.find((o) => o.op === "rect");
	assert.ok(bg, "expected the screen background rect");
	assert.equal(bg.x, 0);
	assert.equal(bg.y, 0);
	assert.equal(bg.w, 690);
	assert.equal(bg.h, 1206);
	assert.ok(
		S.glass.some((o) => o.op === "text" && o.text === "SPRITE STRESS"),
		"expected the stress page title",
	);
	assert.equal(S.ops.length, 0, "the app draws on the phone display, not the overlay");

	// The stress page: an animated light show, far past the sprite budget.
	const eq = spriteEquivalents(S.glass);
	assert.ok(eq > 3 * 360, `the stress page needs ${eq} sprites, the budget is 360`);
	const shown = S.glass.filter((o) => o.op === "text");
	assert.ok(!shown.some((o) => /^[0-9]{3}$/.test(o.text)), "no digit tiles on the stress page");
	const counter = shown.find((o) => /^SPRITES \d+ \/ 360$/.test(o.text));
	assert.ok(counter, "the page shows a sprite counter");
	assert.equal(Number(counter.text.match(/\d+/)[0]), eq, "the counter is the frame's sprite cost");
	const opsLine = shown.find((o) => / OPS$/.test(o.text));
	assert.equal(Number(opsLine.text.match(/(\d+) OPS/)[1]), S.glass.length, "and its op count");
	const dropLine = shown.find((o) => / WOULD DROP \d+$/.test(o.text));
	assert.equal(Number(dropLine.text.match(/(\d+)$/)[1]), eq - 360, "what the atlas path would drop");

	// It animates: the next tick draws a different frame.
	const before = JSON.stringify(S.glass);
	globalThis.__shrikeTick(0.016);
	assert.notEqual(JSON.stringify(S.glass), before, "the stress page animates");

	// Tap again: the info page.
	S.taps["phone-test"] = 1;
	globalThis.__shrikeTick(0.016);
	assert.ok(
		S.glass.some((o) => o.op === "text" && o.text === "Phone Test"),
		"expected the Phone Test info page",
	);

	// Put the phone away: the screen closes.
	S.open = false;
	for (let i = 0; i < 25; i++) globalThis.__shrikeTick(0.016);
	assert.equal(S.glass.length, 0, "the screen closes when the phone is put away");
});
