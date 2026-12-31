// Smoke test for the dev server's browser shim: load shim.js + the Kestrel UI
// testkit (a test-only extension in plain JS,
// crates/shrike-common/assets/testkit/kestrel-ui) in Node, tick, and check the
// ops the page would draw. The testkit covers every feature the UI engine
// draws, so this does not depend on any shipped extension.
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const shim = fs.readFileSync(path.join(here, "../../crates/shrike-core/src/dev/assets/shim.js"), "utf8");
const testkit = fs.readFileSync(
	path.join(here, "../../crates/shrike-common/assets/testkit/kestrel-ui/kestrel-ui.js"),
	"utf8",
);
const layoutWasm = fs.readFileSync(
	path.join(here, "../../crates/shrike-core/src/dev/assets/shrike_layout.wasm"),
);

// The browser shim (shim.js) + the layout wasm + the bundles, in a fresh
// global. `language` is what the "game" reports to `shrike.game.language()`.
function bootIn(language, ...bundles) {
	new Function(shim)();
	globalThis.__shrike.language = language;
	globalThis.__shrikeWasm(new WebAssembly.Instance(new WebAssembly.Module(layoutWasm), {}).exports);
	for (const src of bundles) new Function(src)();
	return globalThis.__shrike;
}

function boot(...bundles) {
	return bootIn("zh-CN", ...bundles);
}

// Text strings on the phone display.
function texts(S) {
	return S.glass.filter((o) => o.op === "text").map((o) => o.text);
}

function has(S, s) {
	return texts(S).includes(s);
}

// The page counter the testkit draws in its footer.
function pageOf(S) {
	return texts(S).find((t) => /^page \d\/5$/.test(t));
}

// Open the phone with the testkit's tile tapped.
function open(S) {
	S.vw = 1920;
	S.vh = 1080;
	S.open = true;
	S.taps["kestrel-ui"] = 1;
	globalThis.__shrikeTick(0.016);
}

function key(S, ...keys) {
	S.keys.push(...keys);
	globalThis.__shrikeTick(0.016);
}

test("browser shim: the testkit registers its tile and draws nothing while the phone is closed", () => {
	const S = boot(testkit);
	S.vw = 1920;
	S.vh = 1080;
	S.open = false;
	globalThis.__shrikeTick(0.016);
	assert.equal(S.glass.length, 0, "closed phone draws nothing");
	assert.equal(S.ops.length, 0, "the overlay is empty too");
	assert.equal(S.apps.length, 1, "one tile");
	assert.equal(S.apps[0].id, "kestrel-ui");
	assert.equal(S.apps[0].label, "Kestrel UI");
	assert.ok(S.logs.includes("kestrel ui testkit loaded"), "load log: " + S.logs.join(" | "));
	assert.ok(!S.logs.some((l) => l.includes("error")), "no errors: " + S.logs.join(" | "));
});

test("browser shim: opening the app draws the primitives page on the phone display only", () => {
	const S = boot(testkit);
	open(S);
	assert.equal(S.active, "kestrel-ui");
	assert.equal(pageOf(S), "page 1/5");
	assert.ok(has(S, "KESTREL UI"));
	assert.ok(has(S, "viewport 1920x1080"), "the preview viewport: " + texts(S).join(" | "));
	assert.ok(
		texts(S).some((t) => /^layout \d+$/.test(t) && t !== "layout 0"),
		"the layout engine ran: " + texts(S).join(" | "),
	);
	assert.ok(
		texts(S).some((t) => /^width \d+$/.test(t)),
		"measureText returned a width: " + texts(S).join(" | "),
	);
	assert.ok(texts(S).some((t) => /^tick \d+$/.test(t)), "the tick counter is drawn");
	// Every primitive the UI engine has is on the page.
	const ops = S.glass;
	const bg = ops.find((o) => o.op === "rect" && o.x === 0 && o.y === 0 && o.w === 690 && o.h === 1206);
	assert.ok(bg, "the screen background covers the whole display");
	assert.ok(ops.some((o) => o.op === "rect" && o.rad === 24), "a rounded rect");
	assert.ok(ops.some((o) => o.op === "rect" && o.rad === 0 && o.w === 610 && o.h === 70), "a square rect");
	assert.ok(ops.some((o) => o.op === "outline" && o.rad === 16 && o.t === 3), "an outline");
	assert.ok(ops.some((o) => o.op === "line" && o.t === 2), "a line");
	assert.ok(ops.some((o) => o.op === "gradient" && o.dir === 0 && o.rad === 12), "a left to right gradient");
	assert.ok(ops.some((o) => o.op === "gradient" && o.dir === 1 && o.rad === 0), "a top to bottom gradient");
	const centre = ops.find((o) => o.op === "text" && o.text === "centre");
	assert.equal(centre.align, 1, "centred text");
	assert.equal(centre.weight, 1, "bold text");
	const right = ops.find((o) => o.op === "text" && o.text === "right");
	assert.equal(right.align, 2, "right aligned text");
	const cut = ops.find((o) => o.op === "text" && String(o.text).startsWith("text that is cut"));
	assert.equal(cut.max, 240, "textMax carries its max width");
	// Opening the app raised a toast; the overlay carries it and nothing else.
	assert.equal(S.toasts.length, 1);
	assert.equal(S.toasts[0].text, "Kestrel UI: opened");
	assert.ok(
		S.ops.some((o) => o.op === "text" && o.text === "Kestrel UI: opened"),
		"the toast is on the overlay",
	);
	assert.ok(!has(S, "Kestrel UI: opened"), "the toast is not on the phone display");
	assert.ok(
		!S.ops.some((o) => o.op === "rect" && o.w === 690),
		"the screen is not drawn on the overlay",
	);
	assert.ok(
		!S.ops.some((o) => o.op === "text" && o.text === "KESTREL UI"),
		"the screen text is not drawn on the overlay",
	);
});

test("browser shim: Right / Left keys and taps walk the testkit's pages", () => {
	const S = boot(testkit);
	open(S);
	key(S, "right");
	assert.equal(pageOf(S), "page 2/5");
	assert.ok(has(S, "CLIP"));
	// clip / unclip: a rect and a text cut to the box, then a picture file.
	const ops = S.glass;
	const clipAt = ops.findIndex((o) => o.op === "clip");
	assert.ok(clipAt >= 0, "a clip op");
	const clip = ops[clipAt];
	assert.deepEqual([clip.x, clip.y, clip.w, clip.h], [60, 180, 300, 300]);
	const unclipAt = ops.findIndex((o) => o.op === "unclip");
	assert.ok(unclipAt > clipAt, "unclip after the cut");
	const cut = ops.slice(clipAt + 1, unclipAt);
	assert.ok(cut.some((o) => o.op === "rect" && o.w === 600), "the rect is drawn past the clip box");
	assert.ok(cut.some((o) => o.op === "text" && String(o.text).startsWith("clipped text")), "the text is drawn past the clip box");
	const pic = ops.find((o) => o.op === "image" && o.id === "dot");
	assert.ok(pic && pic.file === "dot.png", "the picture op");
	assert.deepEqual([pic.x, pic.y, pic.w, pic.h], [40, 520, 128, 128]);

	key(S, "right");
	assert.equal(pageOf(S), "page 3/5");
	assert.ok(has(S, "VIDEO"));
	const frame = S.glass.find((o) => o.op === "image" && o.id === "clip");
	assert.ok(frame, "the videoFrame op");
	assert.deepEqual([frame.x, frame.y, frame.w, frame.h], [40, 170, 610, 305]);
	assert.ok(
		texts(S).some((t) => /^frame \d+\/7710 PLAYING$/.test(t)),
		"the video handle reports its state: " + texts(S).join(" | "),
	);

	key(S, "right");
	assert.equal(pageOf(S), "page 4/5");
	assert.ok(has(S, "TEXT"));
	assert.ok(has(S, "type here"), "an empty field shows its placeholder");

	key(S, "right");
	assert.equal(pageOf(S), "page 5/5");
	assert.ok(has(S, "LIVE"));
	const still = JSON.stringify(S.glass);
	globalThis.__shrikeTick(0.016);
	assert.notEqual(JSON.stringify(S.glass), still, "the live page animates every tick");

	key(S, "right");
	assert.equal(pageOf(S), "page 1/5", "Right wraps around");
	key(S, "left");
	assert.equal(pageOf(S), "page 5/5", "Left goes back");
	key(S, "left");
	assert.equal(pageOf(S), "page 4/5");
	// A tap on the screen moves to the next page too.
	S.taps["kestrel-ui"] = 1;
	globalThis.__shrikeTick(0.016);
	assert.equal(pageOf(S), "page 5/5", "a tap moves to the next page");
	assert.ok(!S.logs.some((l) => l.includes("error")), "no errors: " + S.logs.join(" | "));
});

test("browser shim: closing the phone clears the screen and reopening resumes the page", () => {
	const S = boot(testkit);
	open(S);
	key(S, "right");
	assert.ok(has(S, "CLIP"));
	S.open = false;
	globalThis.__shrikeTick(0.016);
	assert.equal(S.glass.length, 0, "closed phone draws nothing");
	S.open = true;
	S.taps["kestrel-ui"] = 1;
	globalThis.__shrikeTick(0.016);
	assert.ok(has(S, "CLIP"), "reopening resumes the page it was on");
	assert.equal(S.toasts[S.toasts.length - 1].text, "Kestrel UI: opened", "opening again raises the toast again");
});

test("browser shim: the testkit's tick listener publishes on the bus and logs no errors", () => {
	const S = boot(testkit);
	const bus = globalThis.shrike.bus;
	for (let i = 0; i < 11; i++) globalThis.__shrikeTick(0.016);
	let slot = bus.get("kestrel-ui.tick");
	assert.ok(slot, "the tick listener published on the bus");
	assert.equal(slot.value.ticks, 11, "every tenth tick (and the first) publishes: " + JSON.stringify(slot));
	assert.ok(slot.value.dt > 0, "the tick delta is published with it");
	assert.ok(!S.logs.some((l) => l.includes("error")), "no errors: " + S.logs.join(" | "));
});

test("browser shim: host.openUrl only opens http(s) and storage keeps plain values", () => {
	const S = boot(`
		shrike.host.openUrl("https://example.com/");
		shrike.host.openUrl("javascript:alert(1)");
		shrike.storage.plain.set("count", 1);
	`);
	assert.deepEqual(S.openedUrls, ["https://example.com/"]);
	assert.equal(globalThis.shrike.storage.plain.get("count"), 1);
});
