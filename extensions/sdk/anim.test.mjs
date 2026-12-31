// Node tests for the runtime's native animation API (`shrike.anim`) as the
// browser preview shim implements it (crates/shrike-core/src/dev/assets/shim.js,
// same API as Core's anim.rs) and for the text helpers of ui.ts.
// Run: pnpm test   (from extensions/; Node >= 23.6)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { textCenterY, textTop } from "./ui.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const assets = path.join(here, "../../crates/shrike-core/src/dev/assets");
new Function(fs.readFileSync(path.join(assets, "shim.js"), "utf8"))();
const anim = globalThis.shrike.anim;

const near = (a, b, eps = 1e-6) => assert.ok(Math.abs(a - b) <= eps, `${a} != ${b}`);

const CURVES = [
	"linear", "inQuad", "outQuad", "inOutQuad", "inCubic", "outCubic", "inOutCubic", "inQuart", "outQuart",
	"inOutQuart", "inQuint", "outQuint", "inOutQuint", "inSine", "outSine", "inOutSine", "inExpo", "outExpo",
	"inOutExpo", "inCirc", "outCirc", "inOutCirc", "inBack", "outBack", "inOutBack", "inElastic", "outElastic",
	"inOutElastic", "inBounce", "outBounce", "inOutBounce",
];

test("every named easing starts at 0 and ends at 1", () => {
	for (const name of CURVES) {
		near(anim.ease(name, 0), 0);
		near(anim.ease(name, 1), 1);
	}
	near(anim.ease("linear", 0.25), 0.25);
	near(anim.ease("outCubic", 0.5), 0.875);
	near(anim.ease("inOutCubic", 0.5), 0.5);
	assert.ok(anim.ease("outBack", 0.7) > 1, "outBack overshoots");
	assert.ok(anim.ease("outBounce", 0.9) < 1, "outBounce bounces");
	assert.throws(() => anim.ease("nope", 0.5), TypeError);
});

test("animate moves the value over the duration and reports progress", () => {
	const seen = [];
	let completed = 0;
	const t = anim.animate(10, 20, {
		duration: 100,
		ease: "linear",
		onUpdate: (v, p) => seen.push([v, p]),
		onComplete: () => completed++,
	});
	assert.equal(t.value, 10);
	assert.equal(t.done, false);
	assert.equal(t.tick(50), 15);
	assert.equal(t.t, 0.5);
	assert.equal(t.done, false);
	assert.equal(t.tick(50), 20);
	assert.equal(t.done, true);
	assert.equal(completed, 1);
	assert.equal(t.tick(50), 20, "stays at the end value");
	assert.equal(completed, 1, "onComplete runs once");
	assert.deepEqual(seen, [
		[15, 0.5],
		[20, 1],
	]);
});

test("delay holds the start value; loop and alternate ping-pong", () => {
	const t = anim.animate(0, 1, { duration: 100, ease: "linear", delay: 50 });
	assert.equal(t.tick(50), 0, "still in the delay");
	assert.equal(t.tick(25), 0.25);
	assert.equal(t.tick(25), 0.5);

	const p = anim.animate(0, 10, { duration: 100, ease: "linear", loop: true, alternate: true });
	assert.equal(p.tick(50), 5);
	assert.equal(p.tick(50), 10);
	assert.equal(p.tick(50), 5, "second pass runs backwards");
	assert.equal(p.tick(50), 0);
	assert.equal(p.done, false, "loops forever");

	const twice = anim.animate(0, 1, { duration: 100, ease: "linear", loop: 1 });
	twice.tick(100);
	assert.equal(twice.value, 1);
	twice.tick(100);
	assert.equal(twice.done, true);
	assert.equal(twice.value, 1);
});

test("cancel stops the tween without completing; restart and seek jump", () => {
	let completed = 0;
	const t = anim.animate(0, 100, { duration: 100, ease: "linear", onComplete: () => completed++ });
	t.tick(30);
	assert.equal(t.value, 30);
	t.cancel();
	t.tick(30);
	assert.equal(t.value, 30);
	assert.equal(t.done, true);
	assert.equal(completed, 0);

	const s = anim.animate(0, 100, { duration: 100, ease: "linear" });
	s.tick(20);
	s.seek(0.5);
	assert.equal(s.value, 50);
	s.restart();
	assert.equal(s.value, 0);
	s.tick(100);
	assert.equal(s.value, 100);
	assert.equal(s.done, true);
});

test("stagger starts each tween after the one before it", () => {
	const list = anim.stagger(0, 1, 3, { duration: 100, ease: "linear", each: 40, delay: 10 });
	assert.equal(list.length, 3);
	list.forEach((t) => t.tick(50)); // 50 ms in: 10 / 50 / 90 -> started at 10, 50, 90
	assert.equal(list[0].value, 0.4);
	assert.equal(list[1].value, 0);
	assert.equal(list[2].value, 0);
	list.forEach((t) => t.tick(50));
	assert.equal(list[0].value, 0.9);
	assert.equal(list[1].value, 0.5);
	assert.equal(list[2].value, 0.1);
});

test("sequence runs tweens one after another", () => {
	const a = anim.animate(0, 1, { duration: 100, ease: "linear" });
	const b = anim.animate(0, 1, { duration: 100, ease: "linear" });
	const seq = anim.sequence([a, b]);
	seq.tick(100);
	assert.equal(a.done, true);
	assert.equal(b.value, 0, "b starts on the next tick");
	seq.tick(100);
	assert.equal(b.done, true);
	assert.equal(seq.done, true);
});

test("anim.to retargets from where the value is", () => {
	anim.forget();
	const t = anim.to("row", 1, { from: 0, duration: 100, ease: "linear" });
	t.tick(50);
	assert.equal(t.value, 0.5);
	assert.equal(anim.to("row", 1, { duration: 100, ease: "linear" }), t, "same target: the same tween");
	const back = anim.to("row", 0, { duration: 100, ease: "linear" });
	back.tick(50);
	assert.equal(back.value, 0.25, "eases back from 0.5 towards 0");
	const other = anim.to("other", 1, { from: 0, duration: 100, ease: "linear" });
	assert.notEqual(other, t);
	anim.forget("row");
	assert.notEqual(anim.to("row", 1, { from: 0 }), back);
});

test("text helpers put text where CSS would", () => {
	// 24 px in a 31.2 px line box: half-leading 1.536 + (0.928 - 0.732) * 24.
	near(textTop(0, 24), (1.3 * 24 - 1.172 * 24) / 2 + 0.196 * 24);
	near(textTop(10, 24), 10 + textTop(0, 24));
	near(textTop(0, 20, 1), (20 - 1.172 * 20) / 2 + 0.196 * 20);
	// 18 px text centred in a 64 px card: its line box starts at 20.3.
	near(textCenterY(0, 64, 18), textTop((64 - 1.3 * 18) / 2, 18));
	near(textCenterY(0, 64, 18), 24.98, 1e-4);
});
