// Node tests for the Shrike UI kit (extensions/sdk/ui.ts).
// Run: pnpm test   (from extensions/; Node >= 23.6 strips the types)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { decodeBatch } from "./test-batch.mjs";
import { h, Fragment, render, parseColor, parseGradient, onFrame } from "./ui.ts";

// The layout engine: Core's Taffy crate as wasm (the dev page's copy), driven
// by the dev shim's `__shrikeWasm` glue.
const here = path.dirname(fileURLToPath(import.meta.url));
const assets = path.join(here, "../../crates/shrike-core/src/dev/assets");
new Function(fs.readFileSync(path.join(assets, "shim.js"), "utf8"))();
globalThis.__shrikeWasm(
	new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(path.join(assets, "shrike_layout.wasm"))), {}).exports,
);

/** Install a recording `shrike.ui` and return the recorded ops. */
/** `layoutFlat` (dev and test shims only): the flat protocol built on the
 * JSON `layout`, which is what the browser preview has (Core runs it flat
 * without JSON). */
function layoutFlatViaJson(layoutJson, nums, texts) {
	const N = nums[2] | 0;
	let i = 3;
	const len = (auto) => {
		const k = nums[i++];
		const v = nums[i++];
		if (k === 0) return auto ? "auto" : undefined;
		return k === 2 ? v * 100 + "%" : v;
	};
	const quad = () => {
		const a = [];
		for (let j = 0; j < 4; j++) {
			const k = nums[i++];
			const v = nums[i++];
			a.push(k === 0 ? 0 : k === 3 ? "auto" : k === 2 ? v * 100 + "%" : v);
		}
		return a;
	};
	const DIRS = ["row", "column", "row-reverse", "column-reverse"];
	const JUS = ["flex-start", "flex-end", "center", "space-between", "space-around", "space-evenly"];
	const ALI = ["stretch", "flex-start", "flex-end", "center", "baseline"];
	const nodes = [];
	for (let k = 0; k < N; k++) {
		const kind = nums[i++];
		const s = {
			display: ["flex", "block", "grid", "none"][nums[i++]],
			boxSizing: "border-box",
			position: nums[i++] ? "absolute" : "relative",
			flexDirection: DIRS[nums[i++]],
			justifyContent: JUS[nums[i++]],
			alignItems: ALI[nums[i++]],
			overflow: nums[i++] ? "hidden" : "visible",
			flexGrow: nums[i++],
			margin: quad(),
			padding: quad(),
		};
		s.top = len(true);
		s.right = len(true);
		s.bottom = len(true);
		s.left = len(true);
		s.width = len(false);
		s.height = len(false);
		s.minWidth = len(false);
		s.minHeight = len(false);
		s.maxWidth = len(false);
		s.maxHeight = len(false);
		const gap = nums[i++];
		if (gap) {
			s.rowGap = gap;
			s.columnGap = gap;
		}
		for (const key of Object.keys(s)) if (s[key] === undefined) delete s[key];
		const node = { s };
		if (kind === 1) {
			node.t = texts[nums[i + 3]];
			node.fs = nums[i];
			node.fw = nums[i + 1];
			node.lh = nums[i + 2];
			i += 5;
		} else {
			const c = nums[i++];
			node.c = nums.slice(i, i + c);
			i += c;
		}
		nodes.push(node);
	}
	const res = JSON.parse(layoutJson(JSON.stringify({ w: nums[0], h: nums[1], n: nodes })));
	if (!res || res.error) return { ok: false, error: (res && res.error) || "layout failed" };
	const out = [N];
	for (const b of res.b) out.push(b[0], b[1], b[2], b[3]);
	const lines = [];
	for (let k = 0; k < N; k++) {
		if (nodes[k].t === undefined) continue;
		const ls = res.t && res.t[k] ? res.t[k] : [[nodes[k].t, 0]];
		out.push(ls.length);
		for (const l of ls) {
			lines.push(l[0]);
			out.push(l[1]);
		}
	}
	return { ok: true, n: out, t: lines };
}

function recorder() {
	const ops = [];
	// Telemetry spans are not drawn; tests that care wrap these.
	recorder.spans = [];
	globalThis.shrike = {
		spanBegin: (name) => recorder.spans.push("+" + name),
		spanEnd: () => recorder.spans.push("-"),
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
			layoutFlat: (nums, texts) => layoutFlatViaJson(globalThis.shrike.ui.layout, nums, texts),
			measureText: (text, size, weight) => globalThis.__shrikeMeasure(String(text), size, weight),
			// `shrike.ui.batch`: the flat op list the kit sends, replayed
			// through the same recorder (codes: see sdk/shrike.d.ts).
			batch: (nums, texts) => decodeBatch(nums, texts, globalThis.shrike.ui),
		},
	};
	return ops;
}

test("block: children stack vertically inside the parent's padding", () => {
	const ops = recorder();
	render(
		h(
			"div",
			{ style: { width: 200, height: 100, padding: 10, backgroundColor: "#000" } },
			h("div", { style: { height: 20, backgroundColor: "#f00" } }),
			h("div", { style: { height: 30, backgroundColor: "#0f0" } }),
		),
		100,
		50,
		200,
		100,
	);
	const rects = ops.filter((o) => o[0] === "rect");
	assert.equal(rects.length, 3);
	assert.deepEqual(rects[0].slice(1, 5), [100, 50, 200, 100]);
	assert.deepEqual(rects[1].slice(1, 5), [110, 60, 180, 20]);
	assert.deepEqual(rects[2].slice(1, 5), [110, 80, 180, 30]);
});

test("text wraps to the box width and honours textAlign", () => {
	const ops = recorder();
	render(h("div", { style: { width: 100, color: "#fff", fontSize: 10, textAlign: "center" } }, "hello world"), 0, 0, 100, 100);
	const texts = ops.filter((o) => o[0] === "text");
	assert.equal(texts.length, 1);
	assert.equal(texts[0][3], "hello world");
	assert.equal(texts[0][1], 50); // centred anchor
	// The rasterizer's y is the top of the capitals; a 10 px line box (13 px)
	// puts the baseline 0.64 px (half leading) + 9.28 px (ascent) down, so the
	// cap top is at 2.6.
	assert.ok(Math.abs(texts[0][2] - 2.6) < 1e-6, "cap top at " + texts[0][2]);
	assert.equal(texts[0][4], 10);
	assert.equal(texts[0][9], 1);

	const narrow = recorder();
	render(h("div", { style: { width: 40, fontSize: 10 } }, "hello world"), 0, 0, 40, 40);
	const t2 = narrow.filter((o) => o[0] === "text");
	assert.deepEqual(
		t2.map((o) => o[3]),
		["hello", "world"],
	);
	assert.ok(Math.abs(t2[1][2] - (2.6 + 13)) < 1e-6, "second line one line box lower: " + t2[1][2]);
});

test("text sits in its line box instead of hanging from its top", () => {
	const ops = recorder();
	render(
		h(
			"div",
			{ style: { display: "flex", flexDirection: "row", alignItems: "center", width: 200, height: 40 } },
			h("div", { style: { fontSize: 10, color: "#fff" } }, "Hi"),
		),
		0,
		0,
		200,
		40,
	);
	const t = ops.find((o) => o[0] === "text");
	// 13 px line box centred in the 40 px row (starts at 13.5) + 2.6 px shift.
	assert.ok(Math.abs(t[2] - 16.1) < 1e-6, "cap top at " + t[2]);
	// The glyphs (cap top to descender: 0.976 em) straddle the row centre.
	const centre = t[2] + (0.976 * 10) / 2;
	assert.ok(Math.abs(centre - 20) < 1.1, "glyph centre near the row centre: " + centre);
});

test("flex row: fixed width, flexGrow and space-between", () => {
	const ops = recorder();
	render(
		h(
			"div",
			{ style: { display: "flex", flexDirection: "row", gap: 10, width: 300, height: 50 } },
			h("div", { style: { width: 50, height: 20, backgroundColor: "#fff" } }),
			h("div", { style: { flexGrow: 1, height: 20, backgroundColor: "#fff" } }),
		),
		0,
		0,
		300,
		50,
	);
	const rects = ops.filter((o) => o[0] === "rect");
	assert.equal(rects.length, 2);
	assert.deepEqual(rects[0].slice(1, 5), [0, 0, 50, 20]);
	assert.deepEqual(rects[1].slice(1, 5), [60, 0, 240, 20]);

	const spread = recorder();
	render(
		h(
			"div",
			{ style: { display: "flex", justifyContent: "space-between", width: 200, height: 20 } },
			h("div", { style: { width: 40, height: 10, backgroundColor: "#fff" } }),
			h("div", { style: { width: 40, height: 10, backgroundColor: "#fff" } }),
		),
		0,
		0,
		200,
		20,
	);
	const r2 = spread.filter((o) => o[0] === "rect");
	assert.deepEqual(r2[0].slice(1, 5), [0, 0, 40, 10]);
	assert.deepEqual(r2[1].slice(1, 5), [160, 0, 40, 10]);
});

test("absolute children anchor to the padding box", () => {
	const ops = recorder();
	render(
		h(
			"div",
			{ style: { width: 200, height: 100, padding: 10 } },
			h("div", { style: { position: "absolute", right: 10, bottom: 10, width: 30, height: 20, backgroundColor: "#fff" } }),
		),
		0,
		0,
		200,
		100,
	);
	const rects = ops.filter((o) => o[0] === "rect");
	// right: 10 and bottom: 10 are measured from the padding box (CSS): the
	// padding box of the 200 x 100 border box ends at (200, 100).
	assert.deepEqual(rects[0].slice(1, 5), [160, 70, 30, 20]);
});

test("gradient, border, overflow clip and opacity map to draw ops", () => {
	const ops = recorder();
	render(
		h(
			"div",
			{
				style: {
					width: 100,
					height: 40,
					background: "linear-gradient(180deg, #102030, #405060)",
					borderWidth: 2,
					borderColor: "#fff",
					borderRadius: 8,
					overflow: "hidden",
					opacity: 0.5,
				},
			},
			h("div", { style: { width: 10, height: 10, backgroundColor: "rgba(255, 0, 0, 0.8)" } }),
		),
		0,
		0,
		100,
		40,
	);
	const g = ops.find((o) => o[0] === "gradient");
	assert.ok(g);
	assert.deepEqual(g.slice(1, 5), [0, 0, 100, 40]);
	assert.ok(Math.abs(g[5] - 16 / 255) < 1e-6);
	assert.ok(Math.abs(g[8] - 0.5) < 1e-6); // gradient alpha * opacity
	assert.equal(g[13], 1); // vertical
	const outline = ops.find((o) => o[0] === "outline");
	assert.ok(outline);
	assert.equal(outline[9], 8); // rounding
	assert.equal(outline[10], 2); // thickness
	assert.ok(ops.some((o) => o[0] === "clip"));
	assert.ok(ops.some((o) => o[0] === "unclip"));
	const child = ops.find((o) => o[0] === "rect");
	assert.ok(Math.abs(child[8] - 0.4) < 1e-6); // 0.8 * 0.5
});

test("fragments and function components render without wrapper boxes", () => {
	const ops = recorder();
	const Row = (props) => h("div", { style: { height: 10, backgroundColor: "#fff" } }, props.children);
	render(h(Fragment, null, h(Row, null, "a"), h(Row, null, "b")), 0, 0, 100, 100);
	const rects = ops.filter((o) => o[0] === "rect");
	assert.equal(rects.length, 2);
	assert.deepEqual(rects[0].slice(1, 5), [0, 0, 100, 10]);
	assert.deepEqual(rects[1].slice(1, 5), [0, 10, 100, 10]);
});

test("colors and gradients parse", () => {
	assert.deepEqual(parseColor("#ff8000"), [1, 128 / 255, 0, 1]);
	assert.deepEqual(parseColor("#00000080"), [0, 0, 0, 128 / 255]);
	assert.deepEqual(parseColor("rgba(255, 255, 255, 0.5)"), [1, 1, 1, 0.5]);
	assert.deepEqual(parseColor("transparent"), [0, 0, 0, 0]);
	const g = parseGradient("linear-gradient(90deg, #000, rgba(255, 0, 0, 0.5))");
	assert.equal(g.dir, 0);
	assert.deepEqual(g.to, [1, 0, 0, 0.5]);
	assert.equal(parseGradient("nope"), null);
});

test("a cached tree (render with a key) is re-emitted, and draw-time fields animate in place", () => {
	const ops = recorder();
	const wrap = { height: 50, backgroundColor: "#000", opacity: 1, translateX: 0 };
	const child = { height: 20, backgroundColor: "#f00" };
	const tree = () => h("div", { style: wrap }, h("div", { style: child }));
	render(tree(), 0, 0, 100, 100, "page");
	const first = ops.splice(0);
	assert.equal(first.filter((o) => o[0] === "rect").length, 2);
	// Same key: the same ops again.
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(ops.splice(0), first);
	// opacity / translateX mutated in place: the ops follow, no new key needed.
	wrap.opacity = 0.5;
	wrap.translateX = 10;
	render(tree(), 0, 0, 100, 100, "page");
	const moved = ops.splice(0);
	const rects = moved.filter((o) => o[0] === "rect");
	assert.deepEqual(rects[0].slice(1, 5), [10, 0, 100, 50]);
	assert.ok(Math.abs(rects[0][8] - 0.5) < 1e-6);
	assert.ok(Math.abs(rects[1][8] - 0.5) < 1e-6, "the child fades with its parent");
	// Unchanged again: the ops built for the new values are reused.
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(ops.splice(0), moved);
	// A colour changed in place is not picked up: colours need a new key.
	child.backgroundColor = "#0f0";
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(ops.splice(0), moved);
	// A new key rebuilds the tree.
	render(tree(), 0, 0, 100, 100, "page2");
	const rebuilt = ops.splice(0).filter((o) => o[0] === "rect");
	assert.equal(rebuilt[1][5], 0);
	assert.equal(rebuilt[1][6], 1);
});

test("render reports its phases as spans, and an unchanged cached frame reports none", () => {
	const ops = recorder();
	const wrap = { height: 50, backgroundColor: "#000", translateX: 0 };
	const tree = () => h("div", { style: wrap });
	const spans = () => recorder.spans.splice(0);
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(spans(), ["+kit.build", "-", "+kit.req", "-", "+kit.layout", "-", "+kit.emit", "-", "+kit.batch", "-"]);
	// Same tree, nothing changed: the cached ops go straight out.
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(spans(), []);
	// (the first frame's rect, and the same rect again)
	assert.equal(ops.filter((o) => o[0] === "rect").length, 2);
	// A draw-time field moved: the tree is emitted again (no build, no layout).
	wrap.translateX = 10;
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(spans(), ["+kit.emit", "-", "+kit.batch", "-"]);
	// Same layout request: only the request is rebuilt, the engine is not asked.
	render(tree(), 0, 0, 100, 100, "page2");
	assert.deepEqual(spans(), ["+kit.build", "-", "+kit.req", "-", "+kit.emit", "-", "+kit.batch", "-"]);
});

test("onFrame hooks run before every cached frame and are dropped with the tree", () => {
	const recorder0 = recorder();
	const style = { height: 50, backgroundColor: "#000", translateX: 0 };
	let frames = 0;
	const build = (withHook) => {
		if (withHook) onFrame(() => {
			frames++;
			style.translateX = frames * 5;
		});
		return h("div", { style });
	};
	// Without a key there is no cached tree: the hook is ignored.
	render(build(true), 0, 0, 100, 100);
	assert.equal(frames, 0);
	render(build(true), 0, 0, 100, 100, "page");
	assert.equal(frames, 0, "not on the frame it was built");
	render(build(true), 0, 0, 100, 100, "page");
	assert.equal(frames, 1);
	assert.equal(recorder0.filter((o) => o[0] === "rect").pop()[1], 5);
	render(build(true), 0, 0, 100, 100, "page");
	assert.equal(frames, 2);
	assert.equal(recorder0.filter((o) => o[0] === "rect").pop()[1], 10);
	// A frame without a key drops the cache (and its hooks).
	render(h("div", { style: { height: 10 } }), 0, 0, 100, 100);
	render(build(false), 0, 0, 100, 100, "page");
	render(build(false), 0, 0, 100, 100, "page");
	assert.equal(frames, 2, "the old hook no longer runs");
});
