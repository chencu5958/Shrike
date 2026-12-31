// Node tests for the UI kit's components and store (extensions/sdk/components.ts).
// Run: pnpm test   (from extensions/; Node >= 23.6)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { decodeBatch } from "./test-batch.mjs";
import {
	ActionButton,
	Card,
	h,
	Chip,
	ScrollBox,
	Sheet,
	StatusBar,
	TabBar,
	createStore,
	focusList,
	keepVisible,
	mixColor,
	render,
} from "./ui.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const assets = path.join(here, "../../crates/shrike-core/src/dev/assets");
new Function(fs.readFileSync(path.join(assets, "shim.js"), "utf8"))();
globalThis.__shrikeWasm(
	new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(path.join(assets, "shrike_layout.wasm"))), {}).exports,
);

// A linear stand-in for the runtime's native `shrike.anim` (Core's anim.rs),
// driven by the test clock: enough for the TabBar's sliding pill.
function fakeAnim(now) {
	const live = new Map();
	const tw = (from, to, o) => ({
		from,
		to,
		dur: Math.max(1, o.duration ?? 300),
		delay: Math.max(0, o.delay ?? 0),
		start: null,
		value: from,
		t: 0,
		done: false,
		paused: false,
		tick() {
			const ms = now.t / 1000;
			if (this.start === null) this.start = ms;
			const k = Math.min(1, Math.max(0, (ms - this.start - this.delay) / this.dur));
			this.value = this.from + (this.to - this.from) * k;
			this.t = k;
			if (k >= 1) this.done = true;
			return this.value;
		},
		seek(x) {
			this.value = this.from + (this.to - this.from) * x;
			this.t = x;
			return this;
		},
		restart() {
			this.start = null;
			this.value = this.from;
			this.t = 0;
			this.done = false;
			return this;
		},
		cancel() {
			this.done = true;
		},
	});
	return {
		animate: (from, to, o = {}) => tw(from, to, o),
		to(key, to, o = {}) {
			let e = live.get(key);
			if (!e) {
				e = { tw: tw(o.from ?? 0, to, o), to };
				live.set(key, e);
				return e.tw;
			}
			if (e.to !== to) {
				e.to = to;
				e.tw = tw(e.tw.value, to, o);
			}
			return e.tw;
		},
		forget(key) {
			if (key === undefined) live.clear();
			else live.delete(key);
		},
		ease: (name, t) => t,
	};
}

function recorder(now = { t: 0 }) {
	const ops = [];
	globalThis.shrike = {
		now: () => now.t,
		anim: fakeAnim(now),
		spanBegin: () => {},
		spanEnd: () => {},
		ui: {
			rect: (...a) => ops.push(["rect", ...a]),
			rectOutline: (...a) => ops.push(["outline", ...a]),
			line: (...a) => ops.push(["line", ...a]),
			gradient: (...a) => ops.push(["gradient", ...a]),
			clip: (...a) => ops.push(["clip", ...a]),
			unclip: () => ops.push(["unclip"]),
			text: (...a) => ops.push(["text", ...a]),
			textMax: (...a) => ops.push(["textMax", ...a]),
			viewport: () => [1920, 1080],
			layout: (json) => globalThis.__shrikeLayout(String(json)),
			layoutFlat: (nums, texts) => globalThis.__shrikeLayoutFlat(nums, texts),
			measureText: (text, size, weight) => globalThis.__shrikeMeasure(String(text), size, weight),
			batch: (nums, texts) => decodeBatch(nums, texts, globalThis.shrike.ui),
		},
	};
	return { ops, now };
}

test("store: writes bump the version and notify subscribers", () => {
	const s = createStore({ n: 1, tab: "resp" });
	assert.equal(s.version, 0);
	let calls = 0;
	const off = s.subscribe(() => calls++);
	s.set({ n: 2, tab: "resp" });
	assert.equal(s.version, 1);
	assert.equal(s.get().n, 2);
	assert.equal(calls, 1);
	s.set((prev) => ({ ...prev, n: prev.n + 1 }));
	assert.equal(s.get().n, 3);
	s.update((v) => {
		v.tab = "set";
	});
	assert.equal(s.get().tab, "set");
	assert.equal(s.version, 3);
	off();
	s.set({ n: 0, tab: "resp" });
	assert.equal(calls, 3, "unsubscribed listener is not called");
});

test("focusList: moves with wrap-around, selects by id, clamps set()", () => {
	const f = focusList(["a", "b", "c"]);
	assert.equal(f.id(), "a");
	assert.equal(f.move(1), "b");
	assert.equal(f.move(1), "c");
	assert.equal(f.move(1), "a", "wraps forward");
	assert.equal(f.move(-1), "c", "wraps backward");
	assert.equal(f.move(-5), "a", "5 back from index 2 lands on index 0");
	f.select("c");
	assert.equal(f.index(), 2);
	f.select("missing");
	assert.equal(f.id(), "c", "unknown id keeps the focus");
	f.set(99);
	assert.equal(f.id(), "c");
	f.set(-3);
	assert.equal(f.id(), "a");
	const empty = focusList([]);
	assert.equal(empty.id(), "");
	assert.equal(empty.move(1), "");
});

test("mixColor interpolates the RGB channels", () => {
	assert.equal(mixColor([0, 0, 0], [255, 255, 255], 0), "rgb(0,0,0)");
	assert.equal(mixColor([0, 0, 0], [255, 255, 255], 0.5), "rgb(128,128,128)");
	assert.equal(mixColor([10, 20, 30], [10, 20, 30], 0.7), "rgb(10,20,30)");
});

test("Chip, StatusBar and Card draw their box with the given size", () => {
	const { ops } = recorder();
	render(
		h(
			"div",
			{ style: { width: 300, height: 200, display: "flex", flexDirection: "column" } },
			Chip({ text: "LSPD", color: "#9fd0ff" }),
			StatusBar({ time: "21:30", right: "5G" }),
			Card({ children: h("div", { style: { height: 20 } }), focused: true, glow: 0.5, padding: 12 }),
		),
		0,
		0,
		300,
		200,
	);
	const rects = ops.filter((o) => o[0] === "rect");
	const texts = ops.filter((o) => o[0] === "text");
	assert.ok(texts.some((t) => t.includes("LSPD")));
	assert.ok(texts.some((t) => t.includes("21:30")));
	// The focused card has a 2px border in the accent color, mixed by glow.
	const outline = ops.find((o) => o[0] === "outline" && Math.round(o[5] * 255) === 77 && Math.round(o[6] * 255) === 163 && Math.round(o[7] * 255) === 255);
	assert.ok(outline, "focused card draws the blue ring");
	assert.ok(rects.length >= 2);
});

test("ActionButton uses the red ring when focused and fades it with glow", () => {
	const a = recorder();
	render(ActionButton({ text: "Call", focused: false }), 0, 0, 400, 84);
	const off = a.ops.find((o) => o[0] === "outline");
	assert.ok(off);
	const b = recorder();
	render(ActionButton({ text: "Call", focused: true, glow: 1 }), 0, 0, 400, 84);
	const on = b.ops.find((o) => o[0] === "outline");
	assert.ok(on);
	assert.notDeepEqual(off.slice(5, 9), on.slice(5, 9), "ring colour/alpha differs");
});

test("ScrollBox clips to its box and shifts the content by scrollY at draw time", () => {
	const { ops } = recorder();
	render(
		ScrollBox({
			height: 200,
			scrollY: 50,
			children: h("div", { style: { height: 600, backgroundColor: "#123" } }),
		}),
		0,
		100,
		300,
		200,
	);
	const clip = ops.find((o) => o[0] === "clip");
	assert.deepEqual(clip.slice(1, 5), [0, 100, 300, 200]);
	const rect = ops.find((o) => o[0] === "rect");
	assert.deepEqual(rect.slice(1, 5), [0, 50, 300, 600], "drawn 50px up, still 600 tall");
	assert.equal(ops.filter((o) => o[0] === "unclip").length, 1);
});

test("keepVisible scrolls just enough in both directions and clamps", () => {
	// item below the view: scroll so its bottom is at the view's bottom
	assert.equal(keepVisible(0, 300, 50, 200, 400), 150);
	// item above the view: scroll so its top is at the view's top
	assert.equal(keepVisible(200, 100, 50, 200, 400), 100);
	// already visible: unchanged
	assert.equal(keepVisible(100, 120, 50, 200, 400), 100);
	// clamped to the content end
	assert.equal(keepVisible(0, 380, 50, 200, 400), 230);
	assert.equal(keepVisible(-10, 0, 50, 200, 0), 0);
});

test("TabBar slides the pill to the active tab and lights its label", () => {
	const now = { t: 0 };
	const { ops } = recorder(now);
	const tabs = [
		{ id: "resp", label: "Response" },
		{ id: "call", label: "Call" },
		{ id: "set", label: "Settings" },
	];
	// The screen passes a render key that changes with the state, the bar its
	// own animation key: a tab change rebuilds the tree.
	render(TabBar({ tabs, active: "resp", width: 690, key: "t" }), 0, 0, 690, 96, "t|resp");
	const pill = () => ops.filter((o) => o[0] === "rect" && o[3] === 116 && o[4] === 48).pop();
	const p0 = pill();
	assert.ok(p0, "pill rect drawn");
	// tabW = (690 - 48) / 3 = 214; pill x = 24 + (214 - 116) / 2 = 73
	assert.equal(p0[1], 73);
	const label = (text) => ops.filter((o) => o[0] === "text" && o[3] === text).pop();
	const rgb = (text) => label(text).slice(5, 8).map((v) => Math.round(v * 255));
	assert.deepEqual(rgb("Response"), [0x8c, 0xc4, 0xff], "the active label is lit");
	assert.deepEqual(rgb("Settings"), [0x5c, 0x68, 0x80], "the others are dim");
	// switch to the third tab: the pill eases over 260ms from where it is
	const end = 24 + 2 * 214 + (214 - 116) / 2;
	now.t = 400_000; // shrike.now() is microseconds
	render(TabBar({ tabs, active: "set", width: 690, key: "t" }), 0, 0, 690, 96, "t|set");
	assert.equal(pill()[1], 73, "starts from where it is");
	assert.deepEqual(rgb("Settings"), [0x8c, 0xc4, 0xff], "the new tab is lit at once");
	assert.deepEqual(rgb("Response"), [0x5c, 0x68, 0x80]);
	// Cached frames of the same tree: the hook keeps the pill sliding.
	now.t = 530_000;
	render(TabBar({ tabs, active: "set", width: 690, key: "t" }), 0, 0, 690, 96, "t|set");
	const mid = pill()[1];
	assert.ok(mid > 73 && mid < end, `pill is in transit (${mid})`);
	now.t = 800_000;
	render(TabBar({ tabs, active: "set", width: 690, key: "t" }), 0, 0, 690, 96, "t|set");
	assert.equal(pill()[1], end);
	const labels = ops.filter((o) => o[0] === "text");
	assert.ok(labels.some((l) => l.includes("Response")));
	assert.ok(labels.some((l) => l.includes("Settings")));
});

test("Sheet slides the panel up and fades the backdrop with open", () => {
	const { ops } = recorder();
	render(Sheet({ width: 690, height: 1206, open: 0.5, panelHeight: 600 }), 0, 0, 690, 1206);
	const clip = ops.find((o) => o[0] === "clip");
	assert.deepEqual(clip.slice(1, 5), [0, 0, 690, 1206]);
	// panel top = 1206 - 600 + round(0.5 * 260) = 736
	const panel = ops.filter((o) => o[0] === "rect").find((r) => r[4] === 600);
	assert.equal(panel[2], 736);
	assert.equal(ops.filter((o) => o[0] === "unclip").length, 1);
});
