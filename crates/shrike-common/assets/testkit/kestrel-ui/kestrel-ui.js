// Kestrel UI testkit - a test-only extension written in plain JS (no build
// step). It is the fixture the tests load instead of a shipped extension:
// Core's engine tests (crates/shrike-core/src/engine/tests) and the dev
// shim's tests (packages/shrike/sdk/shim.test.mjs) boot this one bundle and
// check what the UI engine does with it. Every feature the engine draws has
// a place here:
//
//   page 0  KESTREL UI  rect (square / rounded), rectOutline, line, gradient
//                       (both directions), text (3 alignments, 3 weights),
//                       textMax, measureText, layout, viewport
//   page 1  CLIP        clip / unclip (a rect and a text cut to the box) and
//                       shrike.ui.picture (assets/dot.png)
//   page 2  VIDEO       shrike.phone.video("clip", "clip.bin") drawn with
//                       shrike.ui.videoFrame, plus its state
//   page 3  TEXT        a text field: shrike.phone.text() with Backspace,
//                       shrike.phone.textFocus, Enter accepts -> "search - x"
//   page 4  LIVE        an animation that moves every tick (the display must
//                       upload only when the pixels changed)
//
// The tile "Kestrel UI" opens the app and carries its own icon
// (assets/dot.png, `{ icon: "dot.png" }`); Right / Left (or a tap) change
// pages; the app resumes on the page it was on. Opening it raises a toast;
// its tick listener publishes "kestrel-ui.tick" on the bus and a debug metric.
(function () {
	"use strict";

	const PAGES = ["KESTREL UI", "CLIP", "VIDEO", "TEXT", "LIVE"];
	const H = 1206;
	const BG = [0.05, 0.07, 0.1];
	const FG = [0.95, 0.96, 1.0];

	let page = 0;
	let ticks = 0;
	let clip = null;
	let typed = "";
	let submitted = "";

	shrike.log("kestrel ui testkit loaded");
	shrike.debug.metric("kestrel-ui", "ticks", 0, "f");
	shrike.debug.note("kestrel-ui", "loaded v0.1.0");

	// --- the pages --------------------------------------------------------

	function header(w, title) {
		const ui = shrike.ui;
		ui.rect(0, 0, w, H, BG[0], BG[1], BG[2], 1, 0);
		ui.text(40, 70, title, 40, FG[0], FG[1], FG[2], 1, 0, 2);
		ui.text(40, 1120, "page " + (page + 1) + "/" + PAGES.length, 20, 0.6, 0.65, 0.75, 1, 0, 0);
	}

	function layoutCount(w) {
		try {
			const tree = {
				w: w,
				h: 200,
				n: [
					{ s: { display: "flex", flexDirection: "column", padding: 10, rowGap: 8, columnGap: 8 }, c: [1, 2] },
					{ s: { height: 40 } },
					{ s: {}, t: "Kestrel", fs: 24, fw: 1, lh: 28 },
				],
			};
			const out = JSON.parse(shrike.ui.layout(JSON.stringify(tree)));
			return out && out.b ? out.b.length : -1;
		} catch (e) {
			return -1;
		}
	}

	function pagePrimitives(w) {
		const ui = shrike.ui;
		header(w, "KESTREL UI");
		ui.rect(40, 150, w - 80, 90, 0.2, 0.3, 0.6, 1, 24); // rounded rect
		ui.rect(40, 260, w - 80, 70, 0.15, 0.18, 0.24, 1, 0); // square corners
		ui.rectOutline(40, 350, w - 80, 70, 0.9, 0.9, 0.9, 1, 16, 3);
		ui.line(40, 450, w - 40, 450, 1, 1, 1, 1, 2);
		ui.gradient(40, 480, w - 80, 80, 1, 0.4, 0.3, 1, 0.3, 0.4, 1, 1, 0, 12); // left -> right
		ui.gradient(40, 580, w - 80, 80, 0.2, 1, 0.5, 1, 0.2, 0.2, 0.9, 1, 1, 0); // top -> bottom
		ui.text(w / 2, 700, "centre", 24, 1, 1, 1, 1, 1, 1);
		ui.text(w - 40, 750, "right", 24, 1, 1, 1, 1, 2, 0);
		ui.textMax(40, 800, "text that is cut to its box with an ellipsis", 22, 1, 1, 1, 1, 0, 0, 240);
		ui.text(40, 860, "width " + Math.round(ui.measureText("Kestrel", 24, 1)), 20, FG[0], FG[1], FG[2], 1, 0, 0);
		ui.text(40, 910, "viewport " + ui.viewport().join("x"), 20, FG[0], FG[1], FG[2], 1, 0, 0);
		ui.text(40, 960, "layout " + layoutCount(w), 20, FG[0], FG[1], FG[2], 1, 0, 0);
		ui.text(40, 1010, "tick " + ticks, 20, FG[0], FG[1], FG[2], 1, 0, 0);
	}

	function pageClip(w) {
		const ui = shrike.ui;
		header(w, "CLIP");
		ui.clip(60, 180, 300, 300);
		ui.rect(20, 140, 600, 600, 1, 0.3, 0.3, 1, 0); // cut to the clip box
		ui.text(80, 220, "clipped text that runs past the box", 24, 1, 1, 1, 1, 0, 0);
		ui.unclip();
		ui.picture("dot", "dot.png", 40, 520, 128, 128, 1);
		ui.text(40, 680, "picture dot.png 4x4", 22, 1, 1, 1, 1, 0, 0);
	}

	function pageVideo(w) {
		const ui = shrike.ui;
		header(w, "VIDEO");
		if (!clip) {
			ui.text(40, 180, "no video", 24, 1, 1, 1, 1, 0, 0);
			return;
		}
		ui.videoFrame("clip", 40, 170, w - 80, ((w - 80) / 16) * 8, 1);
		const st = clip.state();
		ui.text(
			40,
			440,
			st ? "frame " + st.frame + "/" + st.count + " " + (st.playing ? "PLAYING" : "PAUSED") : "closed",
			24,
			1,
			1,
			1,
			1,
			0,
			0,
		);
	}

	function pageText(w) {
		const ui = shrike.ui;
		header(w, "TEXT");
		ui.rect(40, 170, w - 80, 90, 0.15, 0.18, 0.24, 1, 12);
		ui.text(60, 196, typed === "" ? "type here" : typed, 30, 1, 1, 1, 1, 0, 0);
		if (submitted !== "") {
			ui.text(40, 320, "search \u00b7 " + submitted, 28, 0.6, 0.9, 1, 1, 0, 0);
		}
		shrike.phone.textFocus(true);
	}

	function pageLive(w) {
		const ui = shrike.ui;
		header(w, "LIVE");
		const pulse = 0.5 + 0.5 * Math.sin(ticks * 0.35);
		ui.rect(40, 170, 80 + 480 * pulse, 120, 0.2, 0.7, 1, 1, 16);
		ui.rect(40, 330, 480 * pulse + 8, 24, 1, 0.7, 0.3, 1, 0);
		ui.text(40, 400, "tick " + ticks, 28, 1, 1, 1, 1, 0, 0);
	}

	// --- the app ----------------------------------------------------------

	shrike.phone.app(
		"kestrel-ui",
		"Kestrel UI",
		function (w, h, taps, opened) {
		const phone = shrike.phone;
		for (const key of phone.keys()) {
			if (key === "right") page = (page + 1) % PAGES.length;
			else if (key === "left") page = (page + PAGES.length - 1) % PAGES.length;
			else if (key === "accept" && page === 3) submitted = typed;
		}
		// A tap switches pages; the tap that opens the app only opens it.
		if (taps > 0 && !opened) page = (page + taps) % PAGES.length;
		if (opened) {
			clip = phone.video("clip", "clip.bin");
			shrike.toast("Kestrel UI: opened", "info");
		}
		if (page === 3) {
			for (const ch of phone.text()) {
				if (ch === "\b") typed = typed.slice(0, -1);
				else if (ch === "\u0001") continue; // a lone Shift tap is not text
				else if (ch >= " ") typed += ch;
			}
		} else {
			// Only the text page takes the keyboard.
			phone.textFocus(false);
		}
		switch (page) {
			case 0:
				pagePrimitives(w);
				break;
			case 1:
				pageClip(w);
				break;
			case 2:
				pageVideo(w);
				break;
			case 3:
				pageText(w);
				break;
			default:
				pageLive(w);
		}
		},
		{ icon: "dot.png" },
	);

	// --- the tick listener -------------------------------------------------

	shrike.onTick(
		shrike.profile("kestrel-ui.tick", function (dt) {
			ticks += 1;
			shrike.debug.metric("kestrel-ui", "ticks", ticks, "f");
			if (ticks % 10 === 1) shrike.bus.publish("kestrel-ui.tick", { ticks: ticks, dt: dt });
		}),
	);
})();
