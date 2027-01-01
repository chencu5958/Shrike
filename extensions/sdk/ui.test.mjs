// Node tests for the Shrike UI kit (extensions/sdk/ui.ts).
// Run: pnpm test   (from extensions/; Node >= 23.6 strips the types)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { decodeBatch } from "./test-batch.mjs";
import {
	h,
	Fragment,
	render,
	parseColor,
	parseGradient,
	onFrame,
	resetCss,
	registerCss,
	parseCss,
	hitTest,
	tween,
	tweenColor,
	textTop,
} from "./ui.ts";
import { computeStyle } from "./css.ts";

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
		// The slots after `gap` (see layout_flat.rs).
		s.flexShrink = nums[i++];
		const alignSelf = nums[i++];
		if (alignSelf) s.alignSelf = ["", "flex-start", "flex-end", "center", "baseline", "stretch"][alignSelf];
		const wrap = nums[i++];
		if (wrap) s.flexWrap = ["nowrap", "wrap", "wrap-reverse"][wrap];
		const ratio = nums[i++];
		if (ratio > 0) s.aspectRatio = ratio;
		const bk = nums[i++];
		const bv = nums[i++];
		if (bk === 1) s.flexBasis = bv;
		else if (bk === 2) s.flexBasis = bv * 100 + "%";
		const rowGap = nums[i++];
		const colGap = nums[i++];
		if (rowGap) s.rowGap = rowGap;
		if (colGap) s.columnGap = colGap;
		for (const key of Object.keys(s)) if (s[key] === undefined) delete s[key];
		const node = { s };
		if (kind === 1) {
			node.t = texts[nums[i + 3]];
			node.fs = nums[i];
			node.fw = nums[i + 1];
			node.lh = nums[i + 2];
			if (nums[i + 5]) node.ls = nums[i + 5];
			if (nums[i + 6]) node.nw = true;
			i += 7;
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
		// A stand-in for the runtime's tweens: `to` returns the tween's `from`
		// (or its target when no `from` is given).
		anim: {
			to: (key, to, o) => ({ tick() {}, value: o && o.from !== undefined ? o.from : to }),
			forget: () => {},
		},
		ui: {
			rect: (...a) => ops.push(["rect", ...a]),
			rectOutline: (...a) => ops.push(["outline", ...a]),
			line: (...a) => ops.push(["line", ...a]),
			gradient: (...a) => ops.push(["gradient", ...a]),
			clip: (...a) => ops.push(["clip", ...a]),
			unclip: () => ops.push(["unclip"]),
			text: (...a) => ops.push(["text", ...a]),
			textMax: (...a) => ops.push(["textMax", ...a]),
			picture: (...a) => ops.push(["picture", ...a]),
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
	// A paint-only field (a colour) changed in place is picked up too, without
	// a new key and without a new layout.
	child.backgroundColor = "#0f0";
	render(tree(), 0, 0, 100, 100, "page");
	const recolored = ops.splice(0);
	assert.deepEqual(recolored.filter((o) => o[0] === "rect")[1].slice(5, 8), [0, 1, 0]);
	// Unchanged again: the ops built for the new values are reused.
	render(tree(), 0, 0, 100, 100, "page");
	assert.deepEqual(ops.splice(0), recolored);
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

// ---------------------------------------------------------------------------
// stylesheet cascade, new layout fields, <img>, text extras, hit testing, tweens
// ---------------------------------------------------------------------------

test("a registered stylesheet styles class elements, inline style wins and colour inherits", () => {
	resetCss();
	registerCss(`
		.card { display: flex; flex-direction: column; padding: 10px 20px; background-color: #102030;
		        border-width: 2px; border-color: rgba(255,255,255,0.5); border-radius: 8px; gap: 6px; color: #00ff00; }
		.card > .title { font-size: 20px; font-weight: 700; }
	`);
	const ops = recorder();
	render(
		h(
			"div",
			{ class: "card", style: { width: 200, height: 100, backgroundColor: "#ff0000" } },
			h("div", { class: "title" }, "Hi"),
			h("div", {}, "plain"),
		),
		0,
		0,
		200,
		100,
	);
	resetCss();
	const rect = ops.find((o) => o[0] === "rect");
	assert.ok(rect, "the card box is drawn");
	assert.deepEqual(rect.slice(1, 5), [0, 0, 200, 100]);
	// Inline background wins over the class.
	assert.deepEqual(rect.slice(5, 8), [1, 0, 0]);
	assert.equal(rect[9], 8, "border radius from the class");
	const outline = ops.find((o) => o[0] === "outline");
	assert.ok(outline && outline[9] === 8 && outline[10] === 2, "2 px border, radius 8");
	const texts = ops.filter((o) => o[0] === "text");
	assert.equal(texts.length, 2);
	// `.title`: 20 px bold, inherits the card's green, starts at the padding.
	assert.equal(texts[0][3], "Hi");
	assert.equal(texts[0][4], 20);
	assert.equal(texts[0][10], 2, "bold");
	assert.ok(Math.abs(texts[0][6] - 1) < 1e-6 && Math.abs(texts[0][5]) < 1e-6, "green");
	assert.equal(texts[0][1], 20, "left padding");
	// The plain text: 16 px, green, one gap (6) below the 26 px title line.
	assert.equal(texts[1][4], 16);
	assert.ok(Math.abs(texts[1][6] - 1) < 1e-6, "colour inherited through the card");
	assert.ok(Math.abs(texts[1][2] - textTop(42, 16, 1.3)) < 1e-6, "y = 10 + 26 + 6, got " + texts[1][2]);
});

test("the cascade cache shares computed styles per shape and keeps inline styles per node", () => {
	resetCss();
	registerCss(`.a { color: #ff0000; padding: 4px; } .b { color: #00ff00; }`);
	const el = (cls, styleObj = null) => ({
		tag: "div",
		attrs: {},
		classes: new Set(cls.split(" ")),
		inlineStyle: null,
		styleObj,
		parent: null,
		children: [],
	});
	const cs1 = computeStyle(el("a"), null);
	const cs2 = computeStyle(el("a"), null);
	assert.equal(cs1, cs2, "the same shape resolves to the cached computed style");
	assert.deepEqual(cs1.color, [1, 0, 0, 1]);
	// An inline style on the same shape does not touch the cached style.
	const inline = computeStyle(el("a", { color: "#00ff00", padding: 12 }), null);
	assert.deepEqual(inline.color, [0, 1, 0, 1]);
	assert.equal(inline.padding[0], "12px");
	assert.deepEqual(computeStyle(el("a"), null).color, [1, 0, 0, 1], "the cached style is still the class colour");
	assert.deepEqual(computeStyle(el("b"), null).color, [0, 1, 0, 1], "a different class is a different entry");
	// Sibling position is part of the key (:first-child / :nth-child).
	registerCss(`.a:first-child { padding-top: 9px; }`);
	const p = el("p");
	const k1 = el("a");
	const k2 = el("a");
	k1.parent = p;
	k2.parent = p;
	p.children.push(k1, k2);
	const pcs = computeStyle(p, null);
	assert.equal(computeStyle(k1, pcs).padding[0], "9px");
	assert.equal(computeStyle(k2, pcs).padding[0], "4px", "the second sibling keeps the class padding");
	// A reset forgets the cache with the rules.
	resetCss();
	assert.deepEqual(computeStyle(el("a"), null).color, [1, 1, 1, 1]);
});

test("strict stylesheets reject kit-only property names and unsupported transforms", () => {
	assert.throws(() => parseCss(".a { padding-x: 4px; }", { strict: true }), /unsupported property 'padding-x'/);
	assert.throws(() => parseCss(".a { transform: scale(2); }", { strict: true }), /unsupported transform/);
	assert.throws(() => parseCss(".a { overflow: clip; }", { strict: true }), /unsupported overflow/);
	assert.doesNotThrow(() => parseCss(".a { padding: 4px 8px; border: 1px solid #fff; transform: translateX(4px); }", { strict: true }));
	// Without strict a kit-only name is skipped, not thrown.
	assert.doesNotThrow(() => parseCss(".a { padding-x: 4px; }"));
});

test("class styles pass flex-wrap, aspect-ratio, gaps and align-self to the layout", () => {
	resetCss();
	registerCss(`
		.row { display: flex; flex-direction: row; flex-wrap: wrap; row-gap: 6px; column-gap: 10px; align-items: flex-start; }
		.box { width: 80px; aspect-ratio: 2; background-color: #ffffff; }
		.end { align-self: flex-end; }
	`);
	const ops = recorder();
	render(
		h("div", { class: "row", style: { width: 200, height: 120 } }, h("div", { class: "box" }), h("div", { class: "box end" }), h("div", { class: "box" })),
		0,
		0,
		200,
		120,
	);
	resetCss();
	const rects = ops.filter((o) => o[0] === "rect").map((o) => o.slice(1, 5));
	assert.equal(rects.length, 3);
	assert.deepEqual(rects[0], [0, 0, 80, 40], "aspect ratio 2: 80 x 40");
	assert.equal(rects[1][0], 90, "column gap 10 between the first two");
	assert.equal(rects[1][2], 80);
	assert.equal(rects[2][0], 0, "the third box wrapped");
	assert.ok(rects[2][1] >= 46, "below the first row (at least 40 + row gap 6), got " + rects[2][1]);
});

test("<img src> draws a picture op at the layout box", () => {
	const ops = recorder();
	render(
		h("div", { style: { padding: 10, display: "flex", flexDirection: "row" } }, h("img", { src: "avatar.png", id: "avatar", style: { width: 40, height: 40 } })),
		5,
		5,
		100,
		60,
	);
	const pic = ops.find((o) => o[0] === "picture");
	assert.ok(pic, "a picture op");
	assert.deepEqual(pic.slice(1, 7), ["kit:avatar", "avatar.png", 15, 15, 40, 40]);
});

test("ellipsis, max lines and letter spacing map to the text ops", () => {
	const ops = recorder();
	render(h("div", { style: { width: 120, fontSize: 16, whiteSpace: "nowrap", textOverflow: "ellipsis" } }, "a very long line that does not fit"), 0, 0, 120, 40);
	const cut = ops.find((o) => o[0] === "textMax");
	assert.ok(cut, "text_max op");
	assert.equal(cut[3], "a very long line that does not fit");
	assert.equal(cut[11], 120, "cut at the box width");

	const spaced = recorder();
	render(h("div", { style: { fontSize: 16, letterSpacing: 2 } }, "abc"), 0, 0, 100, 40);
	const sp = spaced.find((o) => o[0] === "textMax");
	assert.ok(sp && sp[11] === 0 && sp[12] === 2, "letter spacing travels as the last argument");

	const capped = recorder();
	render(h("div", { style: { width: 60, fontSize: 16, maxLines: 1 } }, "one two three four five six seven eight nine ten eleven twelve"), 0, 0, 60, 80);
	assert.equal(capped.filter((o) => o[0] === "text").length, 1, "only the first line is drawn");
});

test("hitTest reports the topmost id under a point", () => {
	render(
		h(
			"div",
			{ id: "panel", style: { width: 200, height: 100 } },
			h("div", { id: "row1", style: { height: 40, backgroundColor: "#111111" } }),
			h("div", { id: "row2", style: { height: 40, marginLeft: 50, backgroundColor: "#222222" } }),
		),
		10,
		20,
		200,
		100,
	);
	assert.equal(hitTest(30, 30), "row1");
	assert.equal(hitTest(70, 80), "row2");
	assert.equal(hitTest(30, 80), "panel", "left of row2 (its margin left), inside the panel");
	assert.equal(hitTest(300, 300), null);
});

test("tween / tweenColor write into the style object they drive", () => {
	const rec = recorder();
	const style = { opacity: 1 };
	assert.equal(tween(style, "opacity", 1, 200, { from: 0 }), 0);
	assert.equal(style.opacity, 0);
	globalThis.shrike.anim = { to: () => ({ tick() {}, value: 1 }), forget: () => {} };
	assert.equal(tween(style, "opacity", 1, 200), 1);
	assert.equal(style.opacity, 1);
	globalThis.shrike.anim = { to: () => ({ tick() {}, value: 0.5 }), forget: () => {} };
	const box = { borderColor: "rgba(0,0,0,1)" };
	// The first target is taken as is (nothing to travel from).
	assert.equal(tweenColor(box, "borderColor", "rgba(0,0,0,1)", 100), "rgba(0,0,0,1)");
	// A new target is mixed from the old one at the tween's value (0.5 here).
	assert.equal(tweenColor(box, "borderColor", "rgba(255,255,255,1)", 100), "rgba(128,128,128,1)");
	assert.equal(box.borderColor, "rgba(128,128,128,1)");
	void rec;
});
