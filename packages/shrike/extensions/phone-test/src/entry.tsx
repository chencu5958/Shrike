/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike Phone Test - TSX + the Shrike UI kit, bundled to phone-test.js.
//
// A phone app drawn on the player's own phone. The app registers a tile on the
// phone home grid ("Phone Test (TS)"); while it is open its screen is a TSX
// component tree laid out by the kit, drawn with the ordinary shrike.ui.*
// calls. Inside an app's draw callback those calls go to the phone display
// (690 x 1206 pixels) instead of the overlay, and the host draws that list on
// the phone's render target bound to the phone entity in the player's hand:
// the screen sits on the 3D phone glass, in perspective, 1:1 with the phone,
// like the game's own apps (the Luau 2.x call screen worked the same way).
//
// Three pages, tap the tile while the app is up to switch (Back returns to the
// phone home, the next launch opens on the stress page again):
//   0. Sprite stress - an animated light show (starfield, radar rings, orbiting
//      particles, outlined squares, rays, a spectrum) that needs far more
//      script sprites than the game gives a script (360 of 400 a frame), with a
//      live counter of what it costs in the old atlas-sprite path. The picture
//      path rasterizes the whole screen into one game picture and draws it with
//      one sprite, so the animation runs and nothing is dropped.
//   1. Home - TSX + kit showcase (animated gradient hero, live stats, rows).
//   2. Showcase - kit components: telemetry bars, equalizer, pipeline rows.
//
// Open: tap the tile on the phone home. Close: put the phone away.
import { h, render } from "@shrike/ui";

const ID = "phone-test";
const LABEL = "Phone Test (TS)";

// What one element costs in the old atlas-sprite path (Shrike's fallback
// renderer): rounded rect 6, plain rect 1, outline 4, line 1, gradient 1,
// one sprite per non-space glyph.
const COST_RECT = 1;
const COST_ROUND = 6;
const COST_OUTLINE = 4;
const COST_LINE = 1;
const COST_GRADIENT = 1;
// Shrike's sprite budget per frame (the game holds 400 for every script).
const SPRITE_BUDGET = 360;

shrike.log("phone test extension loaded (TypeScript)");

// ---------------------------------------------------------------------------
// Kit components (page 1 and page 2)
// ---------------------------------------------------------------------------

function Pill(props: { text: string; color: string }) {
	return (
		<div style={{ paddingX: 16, paddingY: 6, borderRadius: 999, backgroundColor: props.color }}>
			<div style={{ fontSize: 26, fontWeight: 600, color: "#0a0d12" }}>{props.text}</div>
		</div>
	);
}

function Dot(props: { color: string; opacity?: number }) {
	return (
		<div
			style={{
				width: 14,
				height: 14,
				borderRadius: 999,
				backgroundColor: props.color,
				opacity: props.opacity ?? 1,
			}}
		/>
	);
}

function Stat(props: { label: string; value: string; accent?: string }) {
	return (
		<div
			style={{
				flexGrow: 1,
				backgroundColor: "#121a2b",
				borderRadius: 18,
				padding: 18,
				borderWidth: 1,
				borderColor: "#243149",
			}}
		>
			<div style={{ fontSize: 20, color: "#7f8da8" }}>{props.label}</div>
			<div style={{ fontSize: 32, fontWeight: 700, color: props.accent ?? "#e8f0ff", marginTop: 6 }}>
				{props.value}
			</div>
		</div>
	);
}

function InfoRow(props: { label: string; value: string; color: string }) {
	return (
		<div
			style={{
				display: "flex",
				flexDirection: "row",
				justifyContent: "space-between",
				alignItems: "center",
				paddingY: 11,
			}}
		>
			<div style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 14 }}>
				<Dot color={props.color} />
				<div style={{ fontSize: 26, color: "#9fb0cc" }}>{props.label}</div>
			</div>
			<div style={{ fontSize: 26, fontWeight: 600, color: "#e8f0ff" }}>{props.value}</div>
		</div>
	);
}

function Progress(props: { value: number; color: string; height?: number }) {
	const bh = props.height ?? 10;
	const pct = Math.round(Math.max(0, Math.min(1, props.value)) * 100);
	return (
		<div style={{ height: bh, backgroundColor: "#0a1020", borderRadius: 999, marginTop: 14, overflow: "hidden" }}>
			<div style={{ width: pct + "%", height: bh, borderRadius: 999, backgroundColor: props.color }} />
		</div>
	);
}

function Home(props: { w: number; h: number; taps: number; frame: number; t: number }) {
	const pulse = 0.35 + 0.65 * (0.5 + 0.5 * Math.sin(props.t * 3));
	const bar = 0.5 + 0.5 * Math.sin(props.t * 1.3);
	return (
		<div
			style={{
				width: "100%",
				height: props.h,
				background: "linear-gradient(180deg, #0b1226, #04060c)",
				padding: 40,
			}}
		>
			<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
				<div style={{ fontSize: 58, fontWeight: 700, color: "#ffffff" }}>Phone Test</div>
				<Pill text="TS" color="#ffb840" />
			</div>
			<div style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 12, marginTop: 16 }}>
				<Dot color="#38e8a0" opacity={pulse} />
				<div style={{ fontSize: 26, color: "#8fa3c4" }}>live on the 3D phone glass</div>
			</div>

			<div
				style={{
					marginTop: 32,
					borderRadius: 26,
					padding: 30,
					background: "linear-gradient(180deg, #1a2748, #0e1730)",
					borderWidth: 2,
					borderColor: "#2f4270",
				}}
			>
				<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
					<div style={{ fontSize: 44, fontWeight: 700, color: "#ffffff" }}>Shrike Core</div>
					<Pill text="0.1.0" color="#7cc4ff" />
				</div>
				<div style={{ fontSize: 24, color: "#9fb0cc", marginTop: 10 }}>
					QuickJS + TSX → CPU raster → one sprite
				</div>
				<div
					style={{
						height: 10,
						backgroundColor: "#0a1020",
						borderRadius: 999,
						marginTop: 24,
						overflow: "hidden",
					}}
				>
					<div
						style={{
							width: Math.round(bar * 100) + "%",
							height: 10,
							borderRadius: 999,
							background: "linear-gradient(90deg, #38e8a0, #7cc4ff)",
						}}
					/>
				</div>
				<div style={{ display: "flex", flexDirection: "row", gap: 14, marginTop: 26 }}>
					<Stat label="Display" value={props.w + "×" + props.h} />
					<Stat label="Frame" value={String(props.frame)} />
					<Stat label="Taps" value={String(props.taps)} accent="#ffb840" />
				</div>
			</div>

			<div
				style={{
					marginTop: 26,
					borderRadius: 22,
					backgroundColor: "#0e1526",
					borderWidth: 1,
					borderColor: "#1f2c44",
					padding: 24,
				}}
			>
				<div style={{ fontSize: 22, fontWeight: 600, color: "#6f7f9c" }}>SYSTEM</div>
				<InfoRow label="Renderer" value="CPU raster" color="#38e8a0" />
				<InfoRow label="Sprite cost" value="1 / frame" color="#7cc4ff" />
				<InfoRow label="Sprite budget" value="360 / 400" color="#ffb840" />
				<InfoRow label="Layout" value="TSX kit" color="#c78bff" />
			</div>

			<div style={{ marginTop: 26, fontSize: 24, color: "#5f6b7d" }}>
				Tap the tile on the phone home to switch page. Put the phone away to close.
			</div>
		</div>
	);
}

function Showcase(props: { w: number; h: number; frame: number; t: number }) {
	const eq: { h: number; c: string }[] = [];
	for (let i = 0; i < 14; i++) {
		const hh = 26 + 84 * Math.abs(Math.sin(props.t * (2.1 + i * 0.17) + i * 0.55));
		const r = Math.round(120 + 100 * Math.sin(props.t + i * 0.4));
		const g = Math.round(190 + 50 * Math.sin(props.t * 1.3 + i * 0.3));
		eq.push({ h: Math.round(hh), c: "rgb(" + r + ", " + g + ", 255)" });
	}
	const m1 = 0.5 + 0.5 * Math.sin(props.t * 1.1);
	const m2 = 0.5 + 0.5 * Math.sin(props.t * 0.8 + 1.7);
	const m3 = 0.5 + 0.5 * Math.sin(props.t * 1.5 + 3.1);
	return (
		<div
			style={{
				width: "100%",
				height: props.h,
				background: "linear-gradient(180deg, #0c0f1e, #05070f)",
				padding: 40,
			}}
		>
			<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
				<div style={{ fontSize: 58, fontWeight: 700, color: "#ffffff" }}>UI Kit</div>
				<Pill text="TSX" color="#c78bff" />
			</div>
			<div style={{ fontSize: 26, color: "#8fa3c4", marginTop: 12 }}>
				Declarative tree → layout → DrawCmd → one picture
			</div>

			<div
				style={{
					marginTop: 30,
					borderRadius: 24,
					padding: 26,
					backgroundColor: "#0e1526",
					borderWidth: 1,
					borderColor: "#22314d",
				}}
			>
				<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
					<div style={{ fontSize: 30, fontWeight: 600, color: "#d9e6ff" }}>Telemetry</div>
					<Pill text="LIVE" color="#38e8a0" />
				</div>
				<div style={{ fontSize: 22, color: "#7f8da8", marginTop: 18 }}>QuietJS heap</div>
				<Progress value={0.25 + 0.6 * m1} color="#38e8a0" />
				<div style={{ fontSize: 22, color: "#7f8da8", marginTop: 16 }}>Raster budget</div>
				<Progress value={0.2 + 0.55 * m2} color="#7cc4ff" />
				<div style={{ fontSize: 22, color: "#7f8da8", marginTop: 16 }}>Phone link</div>
				<Progress value={0.35 + 0.6 * m3} color="#ffb840" />
			</div>

			<div
				style={{
					marginTop: 26,
					borderRadius: 24,
					padding: 26,
					background: "linear-gradient(180deg, #1a2748, #0e1730)",
					borderWidth: 1,
					borderColor: "#2f4270",
				}}
			>
				<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
					<div style={{ fontSize: 30, fontWeight: 600, color: "#d9e6ff" }}>Equalizer</div>
					<div style={{ fontSize: 22, color: "#7cc4ff" }}>frame {props.frame}</div>
				</div>
				<div style={{ display: "flex", flexDirection: "row", alignItems: "flex-end", gap: 8, marginTop: 22 }}>
					{eq.map((b) => (
						<div style={{ width: 24, height: b.h, borderRadius: 8, backgroundColor: b.c }} />
					))}
				</div>
			</div>

			<div
				style={{
					marginTop: 26,
					borderRadius: 22,
					backgroundColor: "#0e1526",
					borderWidth: 1,
					borderColor: "#1f2c44",
					padding: 24,
				}}
			>
				<div style={{ fontSize: 22, fontWeight: 600, color: "#6f7f9c" }}>PIPELINE</div>
				<InfoRow label="Source" value="TSX / TS" color="#7cc4ff" />
				<InfoRow label="Runtime" value="QuickJS" color="#38e8a0" />
				<InfoRow label="Layout" value="flex / grid" color="#c78bff" />
				<InfoRow label="Output" value="1 sprite" color="#ffb840" />
			</div>
		</div>
	);
}

// ---------------------------------------------------------------------------
// Sprite stress page: drawn op by op (not through the kit) so every op is
// counted, then the counter on screen reports the frame's sprite cost.
// ---------------------------------------------------------------------------

type RGB = [number, number, number];

let sprites = 0;
let ops = 0;

function hsl(h: number, s: number, l: number): RGB {
	const a = s * Math.min(l, 1 - l);
	const f = (n: number) => {
		const k = (((n + h * 12) % 12) + 12) % 12;
		return l - a * Math.max(-1, Math.min(k - 3, Math.min(9 - k, 1)));
	};
	return [f(0), f(8), f(4)];
}

function glyphs(text: string): number {
	return text.replace(/ /g, "").length;
}

function rnd(i: number, salt: number): number {
	let x = (i * 374761393 + salt * 668265263) | 0;
	x = (x ^ (x >>> 13)) * 1274126177;
	x = x ^ (x >>> 16);
	return ((x >>> 0) % 100000) / 100000;
}

function rect(x: number, y: number, w: number, h: number, c: RGB, rad = 0, a = 1) {
	shrike.ui.rect(x, y, w, h, c[0], c[1], c[2], a, rad);
	sprites += rad >= 1 ? COST_ROUND : COST_RECT;
	ops += 1;
}

function outline(x: number, y: number, w: number, h: number, c: RGB, rad: number, t: number, a = 1) {
	shrike.ui.rectOutline(x, y, w, h, c[0], c[1], c[2], a, rad, t);
	sprites += COST_OUTLINE;
	ops += 1;
}

function line(x1: number, y1: number, x2: number, y2: number, c: RGB, t: number, a = 1) {
	shrike.ui.line(x1, y1, x2, y2, c[0], c[1], c[2], a, t);
	sprites += COST_LINE;
	ops += 1;
}

function gradient(x: number, y: number, w: number, h: number, c0: RGB, c1: RGB, dir: number, a0 = 1, a1 = 1) {
	shrike.ui.gradient(x, y, w, h, c0[0], c0[1], c0[2], a0, c1[0], c1[1], c1[2], a1, dir);
	sprites += COST_GRADIENT;
	ops += 1;
}

function label(x: number, y: number, text: string, size: number, c: RGB, align = 0, weight = 0, a = 1) {
	shrike.ui.text(x, y, text, size, c[0], c[1], c[2], a, align, weight);
	sprites += glyphs(text);
	ops += 1;
}

const TITLE = "SPRITE STRESS";
const PILL = "TS";
const STARS = 70;
const PARTICLES = 160;
const SQUARES = 40;
const RAYS = 36;
const BARS = 24;
const RINGS = 5;
const HUD_OPS = 7; // title, pill, pill text, divider, three counters

/// One animated frame of the stress page at time `t` (seconds).
function drawStress(w: number, h: number, t: number): { sprites: number; ops: number } {
	sprites = 0;
	ops = 0;
	const cx = w / 2;
	const cy = 690;

	// Deep-space background (the screen's opaque base rect).
	rect(0, 0, w, h, [0.035, 0.045, 0.09]);

	// Twinkling starfield.
	for (let i = 0; i < STARS; i++) {
		const sx = rnd(i, 1) * w;
		const sy = rnd(i, 2) * h;
		const tw = 0.25 + 0.75 * (0.5 + 0.5 * Math.sin(t * (1.2 + rnd(i, 3) * 2) + rnd(i, 4) * 6.28));
		const s = 2 + rnd(i, 5) * 3;
		rect(sx, sy, s, s, [0.72, 0.82, 1], 0, tw);
	}

	// Faint grid.
	for (let i = 1; i < 8; i++) line((i * w) / 8, 0, (i * w) / 8, h, [0.35, 0.45, 0.8], 1, 0.07);
	for (let i = 1; i < 7; i++) line(0, (i * h) / 7, w, (i * h) / 7, [0.35, 0.45, 0.8], 1, 0.07);

	// Expanding radar rings.
	for (let i = 0; i < RINGS; i++) {
		const ph = (t * 0.45 + i / RINGS) % 1;
		const r = 90 + ph * 430;
		const a = 0.14 + 0.5 * (1 - ph);
		outline(cx - r, cy - r * 0.82, r * 2, r * 1.64, hsl(0.54 + i * 0.04, 0.8, 0.62), 999, 3, a);
	}

	// Radar sweep trail.
	for (let i = 0; i < 5; i++) {
		const a = t * 1.4 - i * 0.085;
		line(cx, cy, cx + Math.cos(a) * 360, cy + Math.sin(a) * 360 * 0.82, [0.35, 1, 0.8], 2, 0.55 - i * 0.11);
	}

	// Pulsing core.
	for (let i = 3; i >= 1; i--) {
		const s = 42 + i * 26 + 6 * Math.sin(t * 3 + i);
		rect(cx - s / 2, cy - s / 2, s, s, [0.4 + 0.18 * i, 0.9, 0.82], 999, 0.12 + 0.06 * (4 - i));
	}

	// Spectrum bars along the bottom.
	for (let i = 0; i < BARS; i++) {
		const bh = 24 + 70 * Math.abs(Math.sin(t * 2.2 + i * 0.45));
		gradient(
			24 + i * 27,
			h - 24 - bh,
			22,
			bh,
			hsl(i / BARS + t * 0.05, 0.9, 0.6),
			hsl(i / BARS + 0.12 + t * 0.05, 0.9, 0.35),
			1,
		);
	}

	// Rays pulsing out of the centre.
	for (let i = 0; i < RAYS; i++) {
		const a = t * 0.35 + (i * Math.PI * 2) / RAYS;
		const r0 = 120 + 30 * Math.sin(t * 1.7 + i);
		const r1 = r0 + 160 + 60 * Math.sin(t * 1.3 + i * 0.7);
		line(
			cx + Math.cos(a) * r0,
			cy + Math.sin(a) * r0,
			cx + Math.cos(a) * r1,
			cy + Math.sin(a) * r1,
			hsl(0.55 + 0.1 * Math.sin(t + i), 0.7, 0.62),
			3,
		);
	}

	// Outlined squares on a slow counter-rotating ring, breathing in size.
	for (let i = 0; i < SQUARES; i++) {
		const a = -t * 0.25 + (i * Math.PI * 2) / SQUARES;
		const s = 26 + 20 * (0.5 + 0.5 * Math.sin(t * 1.5 + i * 0.9));
		outline(
			cx + Math.cos(a) * 300 - s / 2,
			cy + Math.sin(a) * 300 * 0.82 - s / 2,
			s,
			s,
			hsl(i / SQUARES - t * 0.08, 0.8, 0.6),
			8,
			3,
		);
	}

	// Orbiting particles: 40 lanes, alternating direction, colour cycling.
	for (let i = 0; i < PARTICLES; i++) {
		const lane = i % 40;
		const r = 110 + lane * 5.6;
		const speed = (0.5 + (i % 7) * 0.16) * (lane % 2 ? 1 : -1);
		const a = t * speed + i * 2.39996;
		const s = 10 + (i % 5) * 3 + 3 * Math.sin(t * 3 + i);
		rect(
			cx + Math.cos(a) * r - s / 2,
			cy + Math.sin(a) * r * 0.82 - s / 2,
			s,
			s,
			hsl(i / PARTICLES + t * 0.1, 0.9, 0.55),
			s / 2,
		);
	}

	// Corner brackets.
	const m = 22;
	const len = 64;
	const bc: RGB = [0.45, 0.85, 1];
	line(m, m, m + len, m, bc, 4);
	line(m, m, m, m + len, bc, 4);
	line(w - m, m, w - m - len, m, bc, 4);
	line(w - m, m, w - m, m + len, bc, 4);
	line(m, h - m, m + len, h - m, bc, 4);
	line(m, h - m, m, h - m - len, bc, 4);
	line(w - m, h - m, w - m - len, h - m, bc, 4);
	line(w - m, h - m, w - m, h - m - len, bc, 4);

	// Moving scan band.
	const sy = ((t * 140) % (h + 120)) - 60;
	gradient(0, sy, w, 60, [0.45, 0.85, 1], [0.45, 0.85, 1], 1, 0, 0.1);

	// Counter: the total includes the HUD's own sprites, so solve for it.
	const scene = sprites;
	const sceneOps = ops;
	let total = scene;
	let l1 = "";
	let l2 = "";
	let l3 = "";
	for (let k = 0; k < 6; k++) {
		l1 = "SPRITES " + total + " / " + SPRITE_BUDGET;
		l2 = "1 SPRITE DRAWN · " + (sceneOps + HUD_OPS) + " OPS";
		l3 = "ATLAS PATH WOULD DROP " + Math.max(0, total - SPRITE_BUDGET);
		total =
			scene + glyphs(TITLE) + glyphs(PILL) + glyphs(l1) + glyphs(l2) + glyphs(l3) + COST_ROUND + COST_RECT;
	}

	label(24, 22, TITLE, 40, [1, 1, 1], 0, 2);
	rect(w - 24 - 62, 24, 62, 40, [1, 0.72, 0.25], 999);
	label(w - 24 - 31, 30, PILL, 24, [0.04, 0.05, 0.07], 1, 2);
	rect(24, 84, w - 48, 2, [0.25, 0.3, 0.4]);
	label(24, 96, l1, 30, [1, 0.72, 0.25], 0, 2);
	label(24, 136, l2, 20, [0.65, 0.72, 0.85]);
	label(24, 162, l3, 20, [0.55, 0.6, 0.72]);
	return { sprites: total, ops: sceneOps + HUD_OPS };
}

// ---------------------------------------------------------------------------
// Phone app
// ---------------------------------------------------------------------------

let page = 0; // 0 sprite stress, 1 home, 2 showcase
let frames = 0;

const PAGES = ["sprite stress", "home", "showcase"];

// Note: the callback's size parameter is `height`, not `h` - esbuild treats a
// local `h` as the JSX factory and breaks the render call.
// Core calls this only while this app's screen is up; `opened` is the tick a
// tile launch put it up (the opening tap is not an in-app tap), `taps` are
// in-app taps since the last tick.
shrike.phone.app(ID, LABEL, (w: number, height: number, taps: number, opened?: boolean) => {
	if (opened) {
		page = 0;
		frames = 0;
		shrike.log("phone test: open on the " + w + "x" + height + " display (" + PAGES[page] + ")");
	} else if (taps > 0) {
		page = (page + taps) % PAGES.length;
		shrike.log("phone test: page " + PAGES[page]);
	}
	frames += 1;
	const t = shrike.now() / 1e6;
	if (page === 0) {
		const drawn = drawStress(w, height, t);
		if (frames % 30 === 1) {
			shrike.log(
				"phone test: sprite stress: " +
					drawn.sprites +
					" sprites in the atlas path (budget " +
					SPRITE_BUDGET +
					"), " +
					drawn.ops +
					" ops, 1 sprite drawn",
			);
			shrike.debug.metric("phone-test", "atlas sprites", drawn.sprites, "sprites");
			shrike.debug.metric("phone-test", "raster ops", drawn.ops, "ops");
		}
	} else if (page === 2) {
		render(<Showcase w={w} h={height} frame={frames} t={t} />, 0, 0, w, height);
	} else {
		render(<Home w={w} h={height} taps={taps} frame={frames} t={t} />, 0, 0, w, height);
	}
});
