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
		// The slots after `gap` (see `layout_flat.rs`).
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
		// Normalized phone screen rect: the default 16:9 rect.
		rect: [0.775, 0.445, 0.175, 0.485],
		vw: 1280,
		vh: 720,
		cur: "",
		time: 0, // ms since the page started ticking
		// The game's language the preview reports (`shrike.game.language()`):
		// Simplified Chinese by default, set S.language = "en" to preview the
		// English side of a bilingual extension.
		language: "zh-CN",
	};
	// Where the ui ops go: the overlay frame, or the phone display while an
	// app's draw callback runs.
	let target = S.ops;
	const op = (o) => target.push(o);

	// The simulated video / audio clocks behind the handles `phone.video` and
	// `phone.audio` return.
	function videoState(id) {
		const v = S.video;
		if (!v || v.id !== String(id)) return null;
		if (v.playing) {
			v.time += (S.time - v.at) / 1000;
			v.at = S.time;
			if (v.time > v.duration) v.time %= v.duration;
		}
		const frame = Math.floor(v.time * v.fps) % v.count;
		return { frame, count: v.count, fps: v.fps, playing: v.playing, time: v.time, duration: v.duration };
	}
	function audioState(id) {
		const a = S.audio;
		if (!a || a.id !== String(id)) return null;
		if (a.playing) {
			a.time += (S.time - a.at) / 1000;
			a.at = S.time;
			if (a.time > a.duration) a.time %= a.duration;
		}
		return { playing: a.playing, position: a.time, duration: a.duration };
	}
	function audioBands(id, count) {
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
	}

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
		text: (x, y, text, size, r, g, b, a, align, weight, ls) => {
			const o = { op: "text", x, y, text: String(text), size, r, g, b, a, align: align || 0, weight: weight || 0, max: 0 };
			if (ls) o.ls = ls;
			return op(o);
		},
		// A video frame (`shrike.phone.video`): the page records the draw; the
		// browser preview shows a placeholder box (the frame data is only
		// decoded in game).
		videoFrame: (id, x, y, w, h, alpha) =>
			op({ op: "image", id: String(id), x, y, w, h, alpha: alpha === undefined ? 1 : alpha }),
		// A picture file (shrike.ui.picture): recorded like a video frame; the
		// browser preview draws a placeholder box.
		picture: (id, file, x, y, w, h, alpha) => {
			op({ op: "image", id: String(id), file: String(file), x, y, w, h, alpha: alpha === undefined ? 1 : alpha });
			return true;
		},
		textMax: (x, y, text, size, r, g, b, a, align, weight, max, ls) => {
			const o = { op: "text", x, y, text: String(text), size, r, g, b, a, align: align || 0, weight: weight || 0, max: max || 0 };
			if (ls) o.ls = ls;
			return op(o);
		},
		// `shrike.ui.batch`: the same ops the individual calls record, decoded
		// from the flat number list (see the binding `__shrike_ui_batch`).
		batch: (nums, texts) => {
			const t = texts || [];
			let i = 0;
			let k = 0;
			while (i < nums.length) {
				const c = nums[i++];
				if (c === 0) {
					ui.rect(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
					i += 9;
				} else if (c === 1) {
					ui.rectOutline(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9]);
					i += 10;
				} else if (c === 2) {
					ui.line(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
					i += 9;
				} else if (c === 3) {
					ui.gradient(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9], nums[i + 10], nums[i + 11], nums[i + 12], nums[i + 13]);
					i += 14;
				} else if (c === 4) {
					ui.clip(nums[i], nums[i + 1], nums[i + 2], nums[i + 3]);
					i += 4;
				} else if (c === 5) {
					ui.unclip();
				} else if (c === 6) {
					ui.text(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
					i += 9;
				} else if (c === 7) {
					ui.textMax(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9]);
					i += 10;
				} else if (c === 8) {
					ui.picture(t[k++] || "", t[k++] || "", nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4]);
					i += 6;
				} else if (c === 9) {
					ui.textMax(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9], nums[i + 10]);
					i += 11;
				} else {
					return;
				}
			}
		},
		viewport: () => [S.vw, S.vh],
		// Taffy layout + font metrics run as wasm (the same crate Core links):
		// `__shrikeLayout` / `__shrikeMeasure` are installed by the page from
		// `/shrike_layout.wasm` (see `__shrikeWasm` below).

		// The retained node tree (`shrike.ui.patch`): the browser preview draws
		// through the immediate-mode ops only, so the patch is accepted and
		// creates nothing.
		patch: () => [],
		layoutFlat: (nums, texts) => layoutFlatViaJson(shrike.ui.layout, nums, texts),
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
		host: {
			emit: (n, p) => console.log("[shrike] host.emit", n, p),
			// The preview has no browser handoff: record what would be opened.
			openUrl: (url) => {
				url = String(url);
				const ok = /^https?:\/\//i.test(url);
				if (ok) (S.openedUrls = S.openedUrls || []).push(url);
				console.log("[shrike] host.openUrl", url, ok ? "(opened)" : "(only http/https)");
				return ok;
			},
		},
		toast: (text, kind) => S.toasts.push({ text: String(text), kind: kind || "info", until: S.time + 5000 }),
		onTick: (f) => S.ticks.push({ name: S.cur || "", fn: f }),
		// The browser preview has no pause menu: extensions are never paused.
		paused: () => false,
		onResume: () => {},
		// The game's language (the preview defaults to Simplified Chinese).
		game: {
			language: () => S.language,
			// The preview reports the machine's own wall clock as the game's
			// world clock (month 1-based, weekday 0 = Sunday).
			clock: () => {
				const d = new Date();
				return {
					hour: d.getHours(),
					minute: d.getMinutes(),
					second: d.getSeconds(),
					day: d.getDate(),
					month: d.getMonth() + 1,
					year: d.getFullYear(),
					weekday: d.getDay(),
				};
			},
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
		// Storage (in-memory in the preview): plain + secure namespaces with
		// the same API as the runtime's `shrike.storage`.
		storage: (() => {
			const areas = { plain: new Map(), secure: new Map() };
			function area(name) {
				const map = areas[name];
				return {
					get(key) {
						const raw = map.get(String(key));
						return raw === undefined ? null : JSON.parse(raw);
					},
					set(key, value) {
						map.set(String(key), JSON.stringify(value === undefined ? null : value));
						return true;
					},
					remove(key) {
						return map.delete(String(key));
					},
					keys() {
						return [...map.keys()].sort();
					},
					clear() {
						map.clear();
					},
				};
			}
			return { plain: area("plain"), secure: area("secure") };
		})(),
		// Animations: the browser preview's own copy of the runtime's native
		// `shrike.anim` (Core's anim.rs). Same API, plain JS here.
		anim: (() => {
			const curves = {
				linear: (t) => t,
				inQuad: (t) => t * t,
				outQuad: (t) => 1 - (1 - t) * (1 - t),
				inOutQuad: (t) => (t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2),
				inCubic: (t) => t ** 3,
				outCubic: (t) => 1 - (1 - t) ** 3,
				inOutCubic: (t) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2),
				inQuart: (t) => t ** 4,
				outQuart: (t) => 1 - (1 - t) ** 4,
				inOutQuart: (t) => (t < 0.5 ? 8 * t ** 4 : 1 - (-2 * t + 2) ** 4 / 2),
				inQuint: (t) => t ** 5,
				outQuint: (t) => 1 - (1 - t) ** 5,
				inOutQuint: (t) => (t < 0.5 ? 16 * t ** 5 : 1 - (-2 * t + 2) ** 5 / 2),
				inSine: (t) => 1 - Math.cos((t * Math.PI) / 2),
				outSine: (t) => Math.sin((t * Math.PI) / 2),
				inOutSine: (t) => -(Math.cos(Math.PI * t) - 1) / 2,
				inExpo: (t) => (t === 0 ? 0 : 2 ** (10 * t - 10)),
				outExpo: (t) => (t === 1 ? 1 : 1 - 2 ** (-10 * t)),
				inOutExpo: (t) => (t === 0 ? 0 : t === 1 ? 1 : t < 0.5 ? 2 ** (20 * t - 10) / 2 : (2 - 2 ** (-20 * t + 10)) / 2),
				inCirc: (t) => 1 - Math.sqrt(1 - t * t),
				outCirc: (t) => Math.sqrt(1 - (t - 1) * (t - 1)),
				inOutCirc: (t) => (t < 0.5 ? (1 - Math.sqrt(1 - (2 * t) ** 2)) / 2 : (Math.sqrt(1 - (-2 * t + 2) ** 2) + 1) / 2),
				inBack: (t) => 2.70158 * t ** 3 - 1.70158 * t * t,
				outBack: (t) => 1 + 2.70158 * (t - 1) ** 3 + 1.70158 * (t - 1) * (t - 1),
				inOutBack: (t) => {
					const c2 = 1.70158 * 1.525;
					return t < 0.5 ? ((2 * t) ** 2 * ((c2 + 1) * 2 * t - c2)) / 2 : ((2 * t - 2) ** 2 * ((c2 + 1) * (t * 2 - 2) + c2) + 2) / 2;
				},
				inElastic: (t) => {
					const c4 = (2 * Math.PI) / 3;
					return t === 0 || t === 1 ? t : -(2 ** (10 * t - 10)) * Math.sin((t * 10 - 10.75) * c4);
				},
				outElastic: (t) => {
					const c4 = (2 * Math.PI) / 3;
					return t === 0 || t === 1 ? t : 2 ** (-10 * t) * Math.sin((t * 10 - 0.75) * c4) + 1;
				},
				inOutElastic: (t) => {
					const c5 = (2 * Math.PI) / 4.5;
					if (t === 0 || t === 1) return t;
					return t < 0.5 ? -(2 ** (20 * t - 10) * Math.sin((20 * t - 11.125) * c5)) / 2 : (2 ** (-20 * t + 10) * Math.sin((20 * t - 11.125) * c5)) / 2 + 1;
				},
				outBounce: (t) => {
					const n1 = 7.5625;
					const d1 = 2.75;
					if (t < 1 / d1) return n1 * t * t;
					if (t < 2 / d1) return n1 * (t -= 1.5 / d1) * t + 0.75;
					if (t < 2.5 / d1) return n1 * (t -= 2.25 / d1) * t + 0.9375;
					return n1 * (t -= 2.625 / d1) * t + 0.984375;
				},
				inBounce: (t) => 1 - curves.outBounce(1 - t),
				inOutBounce: (t) => (t < 0.5 ? (1 - curves.outBounce(1 - 2 * t)) / 2 : (1 + curves.outBounce(2 * t - 1)) / 2),
			};
			let next = 1;
			const transitions = new Map();
			// S.time is the shim's clock in milliseconds (advanced by __shrikeTick).
			const clockMs = () => S.time;
			class Tw {
				constructor(from, to, o) {
					this.id = 0;
					this.from = from;
					this.to = to;
					this.duration = Math.max(1, o.duration ?? 300);
					this.delay = Math.max(0, o.delay ?? 0);
					this.ease = typeof o.ease === "function" ? o.ease : curves[o.ease] || curves.outCubic;
					const loop = o.loop ?? false;
					this.loops = loop === true ? Infinity : loop === false ? 0 : Math.max(0, Math.floor(loop));
					this.alternate = !!o.alternate;
					this.onUpdate = o.onUpdate;
					this.onComplete = o.onComplete;
					this.elapsed = 0;
					this.pass = 0;
					this.cancelled = false;
					this.finished = false;
					this.lastNow = 0;
					this.cur = from;
					this.curT = 0;
					this.paused = false;
				}
				get value() {
					return this.cur;
				}
				get t() {
					return this.curT;
				}
				get done() {
					return this.cancelled || this.finished;
				}
				at(pass, t) {
					const reverse = this.alternate && pass % 2 === 1;
					const eased = this.ease(t);
					return this.from + (this.to - this.from) * (reverse ? 1 - eased : eased);
				}
				tick(dtMs) {
					if (this.done) return this.cur;
					let dt;
					if (dtMs === undefined) {
						const now = clockMs();
						dt = this.lastNow === 0 ? 0 : Math.max(0, now - this.lastNow);
						this.lastNow = now;
					} else {
						dt = Math.max(0, dtMs);
					}
					if (this.paused) return this.cur;
					this.elapsed += dt;
					if (this.elapsed <= this.delay) return this.cur;
					const local = this.elapsed - this.delay;
					const total = this.duration * (this.loops + 1);
					const clamped = Math.min(local, total);
					let pass = Math.floor(clamped / this.duration);
					let within = clamped - pass * this.duration;
					if (within === 0 && pass > 0) {
						pass -= 1;
						within = this.duration;
					}
					if (pass > this.loops) pass = this.loops;
					const t = within / this.duration;
					const before = this.cur;
					this.pass = pass;
					this.curT = t;
					this.cur = this.at(pass, t);
					const end = clamped >= total;
					if (end) this.finished = true;
					if (this.cur !== before || end) {
						if (this.onUpdate) this.onUpdate(this.cur, this.curT);
					}
					if (end) {
						const cb = this.onComplete;
						this.onComplete = undefined;
						if (cb) cb();
					}
					return this.cur;
				}
				seek(t) {
					if (this.done) return this;
					const clamped = Math.min(1, Math.max(0, t));
					this.elapsed = this.delay + this.pass * this.duration + clamped * this.duration;
					this.curT = clamped;
					this.cur = this.at(this.pass, clamped);
					if (this.onUpdate) this.onUpdate(this.cur, this.curT);
					return this;
				}
				restart() {
					if (this.cancelled) return this;
					this.elapsed = 0;
					this.pass = 0;
					this.finished = false;
					this.cur = this.from;
					this.curT = 0;
					this.lastNow = 0;
					return this;
				}
				cancel() {
					this.cancelled = true;
					this.onComplete = undefined;
				}
			}
			const make = (from, to, o) => {
				const tw = new Tw(from, to, o || {});
				tw.id = next++;
				return tw;
			};
			return {
				animate: (from, to, o) => make(from, to, o),
				to(key, to, o) {
					let e = transitions.get(key);
					if (!e) {
						e = { tw: make(o && o.from !== undefined ? o.from : 0, to, o), to };
						transitions.set(key, e);
						return e.tw;
					}
					if (e.to !== to) {
						e.to = to;
						e.tw = make(e.tw.value, to, o);
					}
					return e.tw;
				},
				forget(key) {
					if (key === undefined || key === null || key === "") transitions.clear();
					else transitions.delete(key);
				},
				stagger(from, to, count, o) {
					const opts = o || {};
					const each = opts.each !== undefined ? opts.each : 60;
					const base = opts.delay || 0;
					const out = [];
					for (let i = 0; i < count; i++) out.push(make(from, to, { ...opts, delay: base + i * each }));
					return out;
				},
				sequence(list) {
					let index = 0;
					let last = 0;
					return {
						get done() {
							return index >= list.length;
						},
						tick(dtMs) {
							let dt;
							if (dtMs === undefined) {
								const now = clockMs();
								dt = last === 0 ? 0 : Math.max(0, now - last);
								last = now;
							} else {
								dt = Math.max(0, dtMs);
							}
							while (index < list.length) {
								const tw = list[index];
								tw.tick(dt);
								if (!tw.done) return;
								index++;
								dt = 0;
								if (dt === 0) return;
							}
						},
						cancel() {
							for (const t of list) t.cancel();
							index = list.length;
						},
					};
				},
				ease(name, t) {
					const fn = curves[name];
					if (!fn) throw new TypeError("unknown easing: " + name);
					return fn(t);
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
			tileTapped: () => S.open,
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
					icon: options && typeof options === "object" ? options.icon : undefined,
					draw,
					keys: options && typeof options === "object" ? options.keys : undefined,
				});
				S.taps[sid] = 0;
			},
			screenRect: () => S.rect.slice(),
			// Video / audio: the browser preview has no frame file or output
			// device, so it simulates a running clock and fake spectrum bands
			// (the page draws the same chrome, progress bar and visualizer).
			// Both return a handle like Core's, with the same methods.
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
				const v = S.video;
				const own = () => S.video && S.video.id === sid;
				return {
					id: sid,
					width: v.width,
					height: v.height,
					count: v.count,
					fps: v.fps,
					duration: v.duration,
					state: () => videoState(sid),
					play: () => {
						if (own()) S.video.playing = true;
					},
					pause: () => {
						if (own()) S.video.playing = false;
					},
					toggle: () => {
						if (!own()) return;
						S.video.playing = !S.video.playing;
						S.video.at = S.time;
					},
					seek: (frame) => {
						if (!own()) return;
						S.video.time = (Number(frame) || 0) / S.video.fps;
						S.video.at = S.time;
					},
					close: () => {
						if (own()) S.video = null;
					},
				};
			},
			audio: (id, file) => {
				const sid = String(id);
				S.audio = { id: sid, file: String(file), duration: 257, playing: true, time: 0, at: S.time };
				const own = () => S.audio && S.audio.id === sid;
				return {
					id: sid,
					duration: 257,
					state: () => audioState(sid),
					bands: (count) => audioBands(sid, count),
					play: () => {
						if (own()) S.audio.playing = true;
					},
					pause: () => {
						if (own()) S.audio.playing = false;
					},
					toggle: () => {
						if (!own()) return;
						S.audio.playing = !S.audio.playing;
						S.audio.at = S.time;
					},
					seek: (seconds) => {
						if (!own()) return;
						S.audio.time = Number(seconds) || 0;
						S.audio.at = S.time;
					},
					stop: () => {
						if (!own()) return;
						S.audio.time = 0;
						S.audio.at = S.time;
					},
					close: () => {
						if (own()) S.audio = null;
					},
				};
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
		// SRK modules: the browser preview has no native modules, so the
		// namespace is empty (a bundle that calls `shrike.srk.<id>.*` must
		// guard for that — the same as on a host that registered none).
		srk: {},
		// HTTP: the browser preview sends real requests through the page's
		// fetch(), with the same Promise contract as Core's shrike.http.fetch.
		// `save` and `onProgress` are only approximated (no file, no bytes).
		http: {
			fetch: (url, options) => {
				const o = options || {};
				const body = o.body === undefined || o.body === null ? "" : String(o.body);
				const method = o.method || (body !== "" ? "POST" : "GET");
				return fetch(String(url), {
					method,
					headers: o.headers || {},
					body: body !== "" ? body : undefined,
				}).then(async (r) => {
					const text = await r.text();
					return {
						ok: r.ok,
						status: r.status,
						size: text.length,
						type: r.headers.get("content-type") || "",
						path: null,
						text: () => text,
						json: () => JSON.parse(text),
					};
				});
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

/** Flat layout for the dev page and the tests: the JSON path behind it. */
globalThis.__shrikeLayoutFlat = (nums, texts) => layoutFlatViaJson(shrike.ui.layout, nums, texts);
