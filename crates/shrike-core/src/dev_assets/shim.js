// Browser stand-in for Core's `shrike` global (served by the Shrike dev server).
//
// It records the same draw ops Core's overlay would replay (rect, outline,
// line, gradient, clip, text), so an extension renders the same in the page and
// in the game. Things that only exist in game (profiling, metrics, toasts from
// Core) are accepted and ignored or approximated.
(function () {
	const S = {
		ticks: [],
		ops: [],
		// Phone display: the ops of the shrike.phone.app screens (690 x 1206).
		glass: [],
		apps: [],
		taps: {},
		// The app whose screen is up, and the one drawn last tick.
		active: "",
		lastActive: "",
		logs: [],
		toasts: [],
		open: false,
		// Normalized phone screen rect: VISE's 16:9 default.
		rect: [0.775, 0.445, 0.175, 0.485],
		vw: 1280,
		vh: 720,
		cur: "",
		time: 0, // ms since the page started ticking
	};
	// Where the ui ops go: the overlay frame, or the phone display while an
	// app's draw callback runs.
	let target = S.ops;
	const op = (o) => target.push(o);

	const ACCENT = {
		info: [0.35, 0.65, 1.0],
		success: [0.2, 0.85, 0.45],
		warning: [1.0, 0.72, 0.25],
		error: [0.95, 0.33, 0.33],
	};

	function toastOp(t) {
		const x = S.vw - 24 - 380;
		const y = S.vh - 24 - 64;
		const c = ACCENT[t.kind] || ACCENT.info;
		op({ op: "rect", x, y, w: 380, h: 64, r: 0.05, g: 0.07, b: 0.1, a: 0.9, rad: 10 });
		op({ op: "rect", x, y, w: 4, h: 64, r: c[0], g: c[1], b: c[2], a: 1, rad: 2 });
		op({ op: "rect", x: x + 16, y: y + 16, w: 32, h: 32, r: c[0], g: c[1], b: c[2], a: 0.18, rad: 8 });
		op({ op: "text", x: x + 62, y: y + 22, text: t.text, size: 18, r: 1, g: 1, b: 1, a: 1, align: 0, weight: 1, max: 300 });
	}

	const ui = {
		rect: (x, y, w, h, r, g, b, a, rad) => op({ op: "rect", x, y, w, h, r, g, b, a, rad: rad || 0 }),
		rectOutline: (x, y, w, h, r, g, b, a, rad, t) =>
			op({ op: "outline", x, y, w, h, r, g, b, a, rad: rad || 0, t: t || 1 }),
		line: (x1, y1, x2, y2, r, g, b, a, t) =>
			op({ op: "line", x1, y1, x2, y2, r, g, b, a, t: t || 1 }),
		gradient: (x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir) =>
			op({ op: "gradient", x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir: dir || 0 }),
		clip: (x, y, w, h) => op({ op: "clip", x, y, w, h }),
		unclip: () => op({ op: "unclip" }),
		text: (x, y, text, size, r, g, b, a, align, weight) =>
			op({
				op: "text",
				x,
				y,
				text: String(text),
				size,
				r,
				g,
				b,
				a,
				align: align || 0,
				weight: weight || 0,
				max: 0,
			}),
		textMax: (x, y, text, size, r, g, b, a, align, weight, max) =>
			op({
				op: "text",
				x,
				y,
				text: String(text),
				size,
				r,
				g,
				b,
				a,
				align: align || 0,
				weight: weight || 0,
				max: max || 0,
			}),
		viewport: () => [S.vw, S.vh],
		// Taffy layout + font metrics run as wasm (the same crate Core links):
		// `__shrikeLayout` / `__shrikeMeasure` are installed by the page from
		// `/shrike_layout.wasm` (see `__shrikeWasm` below).
		layout: (json) => {
			const f = globalThis.__shrikeLayout;
			if (!f) return JSON.stringify({ error: "layout engine not loaded" });
			return f(String(json));
		},
		measureText: (text, size, weight) => {
			const f = globalThis.__shrikeMeasure;
			if (!f) return String(text).length * Number(size) * 0.55;
			return f(String(text), Number(size), Number(weight) || 0);
		},
	};

	// Glue for the layout wasm: `__shrikeWasm(exports)` installs
	// `__shrikeLayout(json)` and `__shrikeMeasure(text, size, weight)`.
	globalThis.__shrikeWasm = (ex) => {
		const enc = new TextEncoder();
		const dec = new TextDecoder();
		const put = (bytes) => {
			const p = ex.shrike_alloc(bytes.length);
			new Uint8Array(ex.memory.buffer, p, bytes.length).set(bytes);
			return p;
		};
		globalThis.__shrikeLayout = (json) => {
			const b = enc.encode(json);
			const p = put(b);
			const r = ex.shrike_layout(p, b.length);
			ex.shrike_free(p, b.length);
			const ptr = Number(r & 0xffffffffn);
			const len = Number(r >> 32n);
			const out = dec.decode(new Uint8Array(ex.memory.buffer, ptr, len));
			ex.shrike_free(ptr, len);
			return out;
		};
		globalThis.__shrikeMeasure = (text, size, weight) => {
			const b = enc.encode(text);
			const p = put(b);
			const w = ex.shrike_measure(p, b.length, size, weight);
			ex.shrike_free(p, b.length);
			return w;
		};
	};

	globalThis.shrike = {
		log: (m) => {
			S.logs.push(String(m));
			console.log("[shrike]", m);
		},
		emit: (n, p) => console.log("[shrike] emit", n, p),
		command: (c) => console.log("[shrike] command", c),
		toast: (text, kind) => S.toasts.push({ text: String(text), kind: kind || "info", until: S.time + 5000 }),
		onTick: (f) => S.ticks.push({ name: S.cur || "", fn: f }),
		now: () => S.time * 1000,
		profile: (name, fn) =>
			function (dt) {
				return fn.call(this, dt);
			},
		spanBegin: () => {},
		spanEnd: () => {},
		debug: { metric: () => {}, note: () => {} },
		phone: {
			close: () => {
				S.active = "";
			},
			open: () => S.open,
			isOpen: () => S.open,
			size: () => [690, 1206],
			app: (id, label, draw) => {
				const sid = String(id);
				S.apps.push({ id: sid, label: label === undefined || label === null ? "" : String(label), draw });
				S.taps[sid] = 0;
			},
			screenRect: () => S.rect.slice(),
			screenPixels: () => {
				const r = S.rect;
				return [
					Math.round(r[0] * S.vw),
					Math.round(r[1] * S.vh),
					Math.round(r[2] * S.vw),
					Math.round(r[3] * S.vh),
				];
			},
		},
		ui,
	};

	globalThis.__shrike = S;
	globalThis.__shrikeReset = () => {
		S.ticks = [];
		S.ops = [];
		S.toasts = [];
		S.glass = [];
		S.cur = "";
	};
	globalThis.__shrikeTick = (dt) => {
		S.time += dt * 1000;
		S.ops = [];
		for (const t of S.ticks) {
			try {
				t.fn(dt);
			} catch (e) {
				S.logs.push("tick error: " + e);
			}
		}
		// The phone apps: only the app whose screen is up draws (its tile was
		// launched last). A launch switches apps, closing the phone closes the
		// screen, and an app that draws nothing closes itself.
		S.glass = [];
		target = S.glass;
		if (!S.open) S.active = "";
		let activeTaps = 0;
		for (const a of S.apps) {
			const taps = S.taps[a.id] || 0;
			S.taps[a.id] = 0;
			if (taps > 0) {
				S.active = a.id;
				activeTaps = taps;
			}
		}
		const active = S.apps.find((a) => a.id === S.active);
		if (active) {
			const opened = S.lastActive !== active.id;
			S.lastActive = active.id;
			const before = S.glass.length;
			try {
				if (typeof active.draw === "function") active.draw(690, 1206, activeTaps, opened);
			} catch (e) {
				S.logs.push("phone app " + active.id + " error: " + e);
			}
			if (S.glass.length === before) {
				S.active = "";
				S.lastActive = "";
			}
		}
		target = S.ops;
		S.toasts = S.toasts.filter((t) => S.time < t.until);
		for (const t of S.toasts) toastOp(t);
	};
})();
