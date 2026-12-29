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
		// Navigation keys for the app screen ("up", "down", ...), taken by keys().
		keys: [],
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
		// The game's language the preview reports (`shrike.game.language()`):
		// Simplified Chinese by default, set S.language = "en" to preview the
		// English side of a bilingual extension.
		language: "zh-CN",
		languageId: 12,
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
		gradient: (x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir, rad) =>
			op({ op: "gradient", x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir: dir || 0, rad: rad || 0 }),
		clip: (x, y, w, h) => op({ op: "clip", x, y, w, h }),
		unclip: () => op({ op: "unclip" }),
		// A video frame: the browser preview has no frame file, so the op is
		// recorded but the page draws nothing for it.
		image: (id, x, y, w, h, a) =>
			op({ op: "image", id: String(id), x, y, w, h, a: a === undefined ? 1 : a }),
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
		// Video/image frames: the page records the draw; the browser preview
		// shows a placeholder box (the frame data is only decoded in game).
		image: (id, x, y, w, h, alpha) =>
			op({ op: "image", id: String(id), x, y, w, h, alpha: alpha === undefined ? 1 : alpha }),
		// A picture file (shrike.ui.picture): recorded like a video frame; the
		// browser preview draws a placeholder box.
		picture: (id, file, x, y, w, h, alpha) =>
			op({ op: "image", id: String(id), file: String(file), x, y, w, h, alpha: alpha === undefined ? 1 : alpha }),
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
		// The browser preview has no pause menu: extensions are never paused.
		paused: () => false,
		onResume: () => {},
		// The game's language (the preview defaults to Simplified Chinese).
		game: {
			language: () => S.language,
			languageId: () => S.languageId,
		},
		// App bus (in-memory, no manifest checks in the preview).
		bus: (() => {
			const slots = new Map();
			const subs = new Map();
			return {
				publish: (k, v) => {
					slots.set(String(k), { value: v, from: S.cur || "", at: S.time });
					return true;
				},
				emit: (k, v) => {
					k = String(k);
					for (const [pat, list] of subs) {
						const hit =
							pat === k ||
							(pat.endsWith(".*") && k.startsWith(pat.slice(0, -1)) && k.length > pat.length - 2);
						if (hit) for (const fn of list.slice()) fn(k, v, S.cur || "");
					}
					return true;
				},
				get: (k) => slots.get(String(k)) || null,
				on: (pat, fn) => {
					const list = subs.get(pat) || [];
					list.push(fn);
					subs.set(pat, list);
					return () => {
						const i = list.indexOf(fn);
						if (i >= 0) list.splice(i, 1);
					};
				},
			};
		})(),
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
			keys: () => {
				const k = S.keys;
				S.keys = [];
				// An app on the phone's own navigation gets no keys.
				const a = S.apps.find((x) => x.id === S.active);
				if (a && (a.keys === false || a.keys === "game")) return [];
				return k;
			},
			// Typed characters: the browser preview has no keyboard feed into
			// the page, so a text field stays empty there.
			text: () => "",
			textFocus: () => {},
			app: (id, label, draw, options) => {
				const sid = String(id);
				S.apps.push({
					id: sid,
					label: label === undefined || label === null ? "" : String(label),
					draw,
					keys: options && typeof options === "object" ? options.keys : undefined,
				});
				S.taps[sid] = 0;
			},
			screenRect: () => S.rect.slice(),
			// Video / audio: the browser preview has no frame file or output
			// device, so it simulates a running clock and fake spectrum bands
			// (the page draws the same chrome, progress bar and visualizer).
			video: (id, file) => {
				const sid = String(id);
				S.video = {
					id: sid,
					file: String(file),
					width: 480,
					height: 360,
					count: 7710,
					fps: 29.97,
					duration: 257.4,
					playing: true,
					time: 0,
					at: S.time,
				};
				return { width: 480, height: 360, count: 7710, fps: 29.97, duration: 257.4 };
			},
			videoState: (id) => {
				const v = S.video;
				if (!v || v.id !== String(id)) return null;
				if (v.playing) {
					v.time += (S.time - v.at) / 1000;
					v.at = S.time;
					if (v.time > v.duration) v.time %= v.duration;
				}
				const frame = Math.floor(v.time * v.fps) % v.count;
				return { frame, count: v.count, fps: v.fps, playing: v.playing, time: v.time, duration: v.duration };
			},
			videoControl: (id, action, value) => {
				const v = S.video;
				if (!v || v.id !== String(id)) return;
				if (action === "close") {
					S.video = null;
					return;
				}
				if (action === "play") v.playing = true;
				else if (action === "pause") v.playing = false;
				else if (action === "toggle") {
					v.playing = !v.playing;
					v.at = S.time;
				} else if (action === "seek") {
					v.time = (Number(value) || 0) / v.fps;
					v.at = S.time;
				}
			},
			audio: (id, file) => {
				const sid = String(id);
				S.audio = { id: sid, file: String(file), duration: 257, playing: true, time: 0, at: S.time };
				return { duration: 257 };
			},
			audioState: (id) => {
				const a = S.audio;
				if (!a || a.id !== String(id)) return null;
				if (a.playing) {
					a.time += (S.time - a.at) / 1000;
					a.at = S.time;
					if (a.time > a.duration) a.time %= a.duration;
				}
				return { playing: a.playing, position: a.time, duration: a.duration };
			},
			audioControl: (id, action, value) => {
				const a = S.audio;
				if (!a || a.id !== String(id)) return;
				if (action === "close") {
					S.audio = null;
					return;
				}
				if (action === "play" || action === "resume") a.playing = true;
				else if (action === "pause") a.playing = false;
				else if (action === "toggle") {
					a.playing = !a.playing;
					a.at = S.time;
				} else if (action === "seek") {
					a.time = Number(value) || 0;
					a.at = S.time;
				} else if (action === "stop") {
					a.time = 0;
					a.at = S.time;
				}
			},
			audioBands: (id, count) => {
				const a = S.audio;
				const n = Math.max(1, Math.min(64, Number(count) || 16));
				if (!a || a.id !== String(id)) return new Array(n).fill(0);
				const t = S.time / 1000;
				const out = [];
				for (let i = 0; i < n; i++) {
					if (!a.playing) {
						out.push(0);
						continue;
					}
					const base = 0.3 + 0.7 * Math.abs(Math.sin(t * (1.6 + i * 0.11) + i * 0.55));
					const env = 0.5 + 0.5 * Math.sin(t * 0.8 + i * 0.3);
					out.push(Math.max(0, Math.min(1, base * env)));
				}
				return out;
			},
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
		// HTTP: the browser preview sends real requests through fetch(), with
		// the same request/state/text polling contract as Core's shrike.http.
		http: (() => {
			const slots = {};
			return {
				request: (id, opts) => {
					const o = opts || {};
					const key = String(id);
					const slot = { state: "pending", ok: false, status: 0, size: 0, path: "", type: "", error: "", body: "" };
					slots[key] = slot;
					const body = o.body === undefined || o.body === null ? "" : String(o.body);
					try {
						fetch(String(o.url), {
							method: o.method || (body !== "" ? "POST" : "GET"),
							headers: o.headers || {},
							body: body !== "" ? body : undefined,
						})
							.then(async (r) => {
								const text = await r.text();
								slot.status = r.status;
								slot.ok = r.ok;
								slot.size = text.length;
								slot.type = r.headers.get("content-type") || "";
								slot.body = text;
								slot.state = "done";
							})
							.catch((e) => {
								slot.state = "error";
								slot.error = String(e);
							});
					} catch (e) {
						slot.state = "error";
						slot.error = String(e);
					}
					return "";
				},
				state: (id) => {
					const s = slots[String(id)];
					return s
						? { state: s.state, ok: s.ok, status: s.status, size: s.size, path: s.path, type: s.type, error: s.error }
						: null;
				},
				text: (id) => {
					const s = slots[String(id)];
					return s && s.state === "done" ? s.body : "";
				},
				release: (id) => {
					delete slots[String(id)];
				},
			};
		})(),
		ui,
	};

	globalThis.__shrike = S;
	globalThis.__shrikeReset = () => {
		S.ticks = [];
		S.ops = [];
		S.toasts = [];
		S.glass = [];
		S.video = null;
		S.audio = null;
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
		} else {
			// No app screen: the next launch is a fresh opening again.
			S.lastActive = "";
		}
		target = S.ops;
		S.toasts = S.toasts.filter((t) => S.time < t.until);
		for (const t of S.toasts) toastOp(t);
	};
})();
