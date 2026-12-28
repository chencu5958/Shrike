// Node tests for the Shrike UI kit (packages/shrike/sdk/ui.ts).
// Run: node --test packages/shrike/sdk/ui.test.mjs   (Node >= 23.6 strips the types)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { h, Fragment, render, parseColor, parseGradient } from "./ui.ts";

// The layout engine: Core's Taffy crate as wasm (the dev page's copy), driven
// by the dev shim's `__shrikeWasm` glue.
const here = path.dirname(fileURLToPath(import.meta.url));
const assets = path.join(here, "../../../crates/shrike-core/src/dev_assets");
new Function(fs.readFileSync(path.join(assets, "shim.js"), "utf8"))();
globalThis.__shrikeWasm(
	new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(path.join(assets, "shrike_layout.wasm"))), {}).exports,
);

/** Install a recording `shrike.ui` and return the recorded ops. */
function recorder() {
	const ops = [];
	globalThis.shrike = {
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
			measureText: (text, size, weight) => globalThis.__shrikeMeasure(String(text), size, weight),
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
	assert.equal(texts[0][2], 0);
	assert.equal(texts[0][4], 10);
	assert.equal(texts[0][9], 1);

	const narrow = recorder();
	render(h("div", { style: { width: 40, fontSize: 10 } }, "hello world"), 0, 0, 40, 40);
	const t2 = narrow.filter((o) => o[0] === "text");
	assert.deepEqual(
		t2.map((o) => o[3]),
		["hello", "world"],
	);
	assert.equal(t2[1][2], 13); // second line at fontSize * lineHeight (1.3)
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
