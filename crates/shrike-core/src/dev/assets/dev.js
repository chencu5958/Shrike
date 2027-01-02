// Dev page logic: a devtools-style view of the running game. The sidebar
// switches between the screens the game sends (the phone app screen over the
// binary /phone.stream, the overlay over SSE), the probe pages rendered here
// from Core's telemetry (`debug` SSE event, so they work when QuickJS is down),
// and the tools (extensions, audio, console, log).
(function () {
	"use strict";
	const $ = (id) => document.getElementById(id);
	const phoneCanvas = $("phone");
	const liveCanvas = $("live");
	const pctx = phoneCanvas.getContext("2d");
	const lctx = liveCanvas.getContext("2d");
	const statusEl = $("status");
	const dotEl = $("dot");
	const mirrorBox = $("mirror");
	const previewBox = $("preview");
	const takeoverBox = $("takeover");

	const VIEWS = {
		phone: { title: "Phone display", sub: "The app screen the game draws on its phone (690 x 1206)" },
		overlay: { title: "Game overlay", sub: "The overlay frame the game is drawing right now" },
		vm: { title: "Probe - VM", sub: "Extension runtime, core counters and the log tail", probe: true },
		perf: { title: "Probe - Perf", sub: "Tick times of the last 120 ticks", probe: true },
		flame: { title: "Probe - Flame", sub: "Spans of the last tick, one row per depth", probe: true },
		custom: { title: "Probe - Custom", sub: "Metrics and notes published by extensions", probe: true },
		extensions: { title: "Extensions", sub: "Loaded packages and the phone apps they register" },
		audio: { title: "Audio", sub: "The tracks an extension has open" },
		console: { title: "Console", sub: "Run JavaScript in the game's QuickJS runtime" },
		logs: { title: "Core log", sub: "Core's log ring (also on the VM probe page)" },
	};
	let view = "phone";
	let st = null; // the last `state` event (extensions, apps, logs, tick, switches)
	let dbg = null; // the last `debug` event (telemetry snapshot)
	let liveOps = null;
	let liveSize = [1280, 720];
	let phoneOps = null;
	let phoneSize = [690, 1206];
	let phoneActive = "";
	let phoneLive = false;
	// The browser may only start audio from a user gesture: unlocked by a
	// click on the takeover switch or anywhere on the page.
	let audioUnlocked = false;

	// --- adaptive sizing: the canvases fill their box, keep the game's
	// aspect ratio, and back themselves at device pixel resolution ---

	const DPR_CAP = 2;

	function fitCanvas(canvas) {
		const dpr = Math.min(DPR_CAP, window.devicePixelRatio || 1);
		const w = Math.round(canvas.clientWidth * dpr);
		const h = Math.round(canvas.clientHeight * dpr);
		if (w <= 0 || h <= 0) return false;
		if (canvas.width !== w || canvas.height !== h) {
			canvas.width = w;
			canvas.height = h;
		}
		return true;
	}

	function setAspect(canvas, w, h) {
		if (w > 0 && h > 0) {
			const ratio = w + " / " + h;
			if (canvas.style.aspectRatio !== ratio) canvas.style.aspectRatio = ratio;
		}
	}

	// --- images of the phone frame: id -> { serial, bmp } ---
	// They arrive inside the frame packets of /phone.stream (JPEG for video
	// frames, PNG for the rest); createImageBitmap decodes them off the main
	// thread. A newer serial never gets replaced by an older decode.

	const images = new Map();

	function takeImage(id, serial, bytes, enc) {
		const cur = images.get(id);
		if (cur && cur.serial >= serial) return;
		const type = enc === "jpg" ? "image/jpeg" : "image/png";
		createImageBitmap(new Blob([bytes], { type }))
			.then((bmp) => {
				const prev = images.get(id);
				if (prev && prev.serial >= serial) {
					bmp.close();
					return;
				}
				if (prev && prev.bmp) prev.bmp.close();
				images.set(id, { serial, bmp });
			})
			.catch(() => {});
	}

	// --- ops renderer: the same op list the game replays on its overlay ---

	function rgba(r, g, b, a) {
		const clamp = (v) => Math.max(0, Math.min(255, Math.round(v * 255)));
		return `rgba(${clamp(r)},${clamp(g)},${clamp(b)},${Math.max(0, Math.min(1, a))})`;
	}

	function roundedPath(ctx, x, y, w, h, r) {
		const rad = Math.max(0, Math.min(r, w / 2, h / 2));
		ctx.beginPath();
		ctx.moveTo(x + rad, y);
		ctx.arcTo(x + w, y, x + w, y + h, rad);
		ctx.arcTo(x + w, y + h, x, y + h, rad);
		ctx.arcTo(x, y + h, x, y, rad);
		ctx.arcTo(x, y, x + w, y, rad);
		ctx.closePath();
	}

	function renderOps(ctx, ops, cw, ch, vw, vh) {
		ctx.setTransform(1, 0, 0, 1, 0, 0);
		ctx.fillStyle = "#15181e";
		ctx.fillRect(0, 0, cw, ch);
		if (!ops || !ops.length) return;
		const scale = Math.min(cw / (vw || 1), ch / (vh || 1));
		ctx.setTransform(scale, 0, 0, scale, 0, 0);
		let clips = 0;
		for (const o of ops) {
			switch (o.op) {
				case "rect":
					ctx.fillStyle = rgba(o.r, o.g, o.b, o.a);
					roundedPath(ctx, o.x, o.y, o.w, o.h, o.rad || 0);
					ctx.fill();
					break;
				case "outline":
					ctx.strokeStyle = rgba(o.r, o.g, o.b, o.a);
					ctx.lineWidth = o.t || 1;
					roundedPath(ctx, o.x + o.t / 2, o.y + o.t / 2, o.w - o.t, o.h - o.t, o.rad || 0);
					ctx.stroke();
					break;
				case "line":
					ctx.strokeStyle = rgba(o.r, o.g, o.b, o.a);
					ctx.lineWidth = o.t || 1;
					ctx.beginPath();
					ctx.moveTo(o.x1, o.y1);
					ctx.lineTo(o.x2, o.y2);
					ctx.stroke();
					break;
				case "gradient": {
					const g =
						o.dir === 1
							? ctx.createLinearGradient(o.x, o.y, o.x, o.y + o.h)
							: ctx.createLinearGradient(o.x, o.y, o.x + o.w, o.y);
					g.addColorStop(0, rgba(o.r0, o.g0, o.b0, o.a0));
					g.addColorStop(1, rgba(o.r1, o.g1, o.b1, o.a1));
					ctx.fillStyle = g;
					roundedPath(ctx, o.x, o.y, o.w, o.h, o.rad || 0);
					ctx.fill();
					break;
				}
				case "text": {
					const weight = o.weight >= 2 ? 700 : o.weight === 1 ? 600 : 400;
					ctx.font = `${weight} ${o.size}px "Segoe UI", "Microsoft YaHei", sans-serif`;
					// The op's y is the top of the capitals (like the in-game text).
					ctx.textBaseline = "alphabetic";
					ctx.textAlign = o.align === 1 ? "center" : o.align === 2 ? "right" : "left";
					ctx.fillStyle = rgba(o.r, o.g, o.b, o.a);
					let text = String(o.text);
					if (o.max > 0) {
						while (text.length > 1 && ctx.measureText(text).width > o.max) text = text.slice(0, -1);
					}
					ctx.fillText(text, o.x, o.y + o.size * 0.711);
					break;
				}
				case "clip":
					ctx.save();
					ctx.beginPath();
					ctx.rect(o.x, o.y, o.w, o.h);
					ctx.clip();
					clips++;
					break;
				case "unclip":
					if (clips > 0) {
						ctx.restore();
						clips--;
					}
					break;
				case "image": {
					const img = images.get(String(o.id));
					if (!img) break;
					ctx.globalAlpha = Math.max(0, Math.min(1, o.a === undefined ? 1 : o.a));
					ctx.imageSmoothingEnabled = true;
					ctx.drawImage(img.bmp, o.x, o.y, o.w, o.h);
					ctx.globalAlpha = 1;
					break;
				}
			}
		}
		while (clips-- > 0) ctx.restore();
	}

	// --- audio: one <audio> element per open track (owner) ---

	const tracks = new Map(); // owner -> { el, url }

	function syncAudio(data) {
		const list = (data && data.tracks) || [];
		const seen = new Set();
		for (const t of list) {
			seen.add(t.owner);
			let tr = tracks.get(t.owner);
			if (!tr) {
				const el = new Audio();
				el.preload = "auto";
				tr = { el, url: "" };
				tracks.set(t.owner, tr);
			}
			if (tr.url !== t.url) {
				tr.url = t.url;
				tr.el.src = t.url;
				tr.el.load();
				tr.el.currentTime = t.position || 0;
			}
			if (t.playing) {
				if (tr.el.paused && audioUnlocked) {
					tr.el.play().catch(() => {});
				}
				if (Math.abs(tr.el.currentTime - (t.position || 0)) > 0.8) tr.el.currentTime = t.position || 0;
			} else {
				if (!tr.el.paused) tr.el.pause();
				if (Math.abs(tr.el.currentTime - (t.position || 0)) > 0.5) tr.el.currentTime = t.position || 0;
			}
		}
		for (const [owner, tr] of tracks) {
			if (seen.has(owner)) continue;
			tr.el.pause();
			tr.el.removeAttribute("src");
			tr.el.load();
			tracks.delete(owner);
		}
		renderAudioStatus(list);
	}

	function renderAudioStatus(list) {
		const out = $("audio");
		if (!list.length) {
			out.textContent = "nothing playing";
			return;
		}
		out.textContent = list
			.map((t) => {
				const sec = (v) => Number(v || 0).toFixed(1);
				const state = t.playing ? "playing" : "paused";
				const where = takeoverBox.checked ? "here" : "in game";
				return `${t.owner}: ${t.id} - ${state} ${sec(t.position)}/${sec(t.duration)} s (${where})`;
			})
			.join("\n");
	}

	// --- small DOM helpers for the probe pages ---

	function clear(node) {
		while (node.firstChild) node.removeChild(node.firstChild);
	}
	function line(parent, text, cls) {
		const d = document.createElement("div");
		d.className = "line" + (cls ? " " + cls : "");
		d.textContent = text;
		parent.appendChild(d);
		return d;
	}
	function sec(parent, text) {
		const d = document.createElement("div");
		d.className = "sec";
		d.textContent = text;
		parent.appendChild(d);
		return d;
	}
	function cell(text, cls) {
		const td = document.createElement("td");
		td.textContent = text;
		if (cls) td.className = cls;
		return td;
	}
	function table(parent, headers, rows) {
		const tb = document.createElement("table");
		tb.className = "ext";
		const head = document.createElement("tr");
		for (const h of headers) {
			const th = document.createElement("th");
			if (typeof h === "string") th.textContent = h;
			else {
				th.textContent = h.text;
				if (h.num) th.style.textAlign = "right";
			}
			head.appendChild(th);
		}
		tb.appendChild(head);
		for (const r of rows) {
			const tr = document.createElement("tr");
			for (const c of r) tr.appendChild(c);
			tb.appendChild(tr);
		}
		parent.appendChild(tb);
		return tb;
	}
	const ms = (us) => (us / 1000).toFixed(2) + " ms";
	function metricText(m) {
		const v = Number(m.value);
		const num = Number.isInteger(v) && Math.abs(v) < 1e12 ? String(v) : v.toFixed(2);
		return m.unit ? num + " " + m.unit : num;
	}

	// --- sidebar views ---

	function setView(id) {
		if (!VIEWS[id]) id = "phone";
		view = id;
		document.querySelectorAll("#nav button.nav").forEach((b) => b.classList.toggle("active", b.dataset.view === id));
		document.querySelectorAll(".view").forEach((v) => v.classList.toggle("active", v.id === "view-" + id));
		const meta = VIEWS[id];
		$("viewTitle").textContent = meta.title;
		$("viewSub").textContent = meta.sub;
		$("topbar").classList.toggle("probe", !!meta.probe);
		if (meta.probe) renderProbe();
		if (id === "extensions") renderExtTable();
	}

	// --- probe pages (rendered here from the Rust telemetry) ---

	function probeView() {
		if (dbg) return { open: !!dbg.open, page: dbg.page, pages: dbg.pages || [] };
		if (st && st.debug) return { open: !!st.debug.open, page: st.debug.page, pages: ["VM", "Perf", "Flame", "Custom"] };
		return null;
	}

	function renderProbe() {
		const pv = probeView();
		$("probeState").textContent = pv
			? `in-game panel: ${pv.open ? "open" : "closed"} · page ${pv.pages[pv.page] || "?"}`
			: "in-game panel: -";
		if (!dbg) {
			if (view === "vm") {
				const page = $("vmPage");
				clear(page);
				line(page, "waiting for telemetry...", "dim");
			} else if (view === "custom") {
				const page = $("customPage");
				clear(page);
				line(page, "waiting for telemetry...", "dim");
			}
			return;
		}
		if (view === "vm") renderVm();
		else if (view === "perf") renderPerf();
		else if (view === "flame") renderFlame();
		else if (view === "custom") renderCustom();
	}

	function renderVm() {
		const page = $("vmPage");
		clear(page);
		const t = dbg;
		sec(page, "QUICKJS RUNTIME");
		line(page, `${t.exts.length} extension(s) · ${t.listeners} tick listener(s) · ${t.budget_ms} ms budget`);
		if (!t.exts.length) {
			line(page, "no extensions loaded", "dim");
		} else {
			const rows = [];
			for (const e of t.exts.slice(0, 9)) {
				const label = e.version ? `${e.name} ${e.version}` : e.name;
				const state = e.error ? ["failed", "bad"] : e.degraded ? ["degraded", "warn"] : ["loaded", "ok"];
				rows.push([
					cell(label),
					cell(state[0], state[1]),
					cell(`${e.last_us} us`, e.last_us > 2000 ? "num bad" : "num"),
				]);
				if (e.error) rows.push([cell(e.error, "err")]);
			}
			const tb = table(page, ["EXTENSION", "STATE", { text: "TICK", num: true }], []);
			for (const r of rows) {
				const tr = document.createElement("tr");
				if (r.length === 1) {
					r[0].colSpan = 3;
					tr.appendChild(r[0]);
				} else {
					for (const c of r) tr.appendChild(c);
				}
				tb.appendChild(tr);
			}
			if (t.exts.length > 9) line(page, `+${t.exts.length - 9} more`, "dim");
		}
		sec(page, "CORE");
		line(page, `ticks ${t.seq} · interrupts ${t.interrupts} · reloads ${t.reloads}`);
		line(page, `ext events ${t.ext_events} · log lines ${t.logs.length}`);
		sec(page, "LOG");
		if (!t.logs.length) line(page, "no log lines yet", "dim");
		const tail = t.logs.slice(-14);
		for (const l of tail) {
			const cls = l.level === "error" ? "bad" : l.level === "warn" ? "warn" : "";
			line(page, `[${Number(l.t).toFixed(1)}] ${l.text}`, cls);
		}
	}

	function renderPerf() {
		const t = dbg;
		const cards = $("perfCards");
		clear(cards);
		const add = (k, v, cls) => {
			const d = document.createElement("div");
			d.className = "card";
			const kk = document.createElement("div");
			kk.className = "k";
			kk.textContent = k;
			const vv = document.createElement("div");
			vv.className = "v" + (cls ? " " + cls : "");
			vv.textContent = v;
			d.append(kk, vv);
			cards.appendChild(d);
		};
		const n = t.samples.length;
		const last = n ? t.samples[n - 1] : null;
		add("tick last", last ? ms(last.total) : "-", last && last.total >= t.hitch_us ? "bad" : last && last.total >= 1000 ? "warn" : "");
		add("tick avg", ms(t.avg_us));
		add("tick max", ms(t.max_us), t.max_us >= t.hitch_us ? "bad" : "");
		add("samples", String(n));
		add("dt", last ? Number(last.dt).toFixed(3) + " s" : "-");
		add("hitches", String(t.hitches), t.hitches ? "warn" : "");
		add("interrupts", String(t.interrupts), t.interrupts ? "bad" : "");
		add("reloads", String(t.reloads));
		const d = $("perfDetail");
		clear(d);
		if (!n) {
			line(d, "no ticks recorded yet", "dim");
			return;
		}
		let worst = t.samples[0];
		for (const s of t.samples) if (s.total > worst.total) worst = s;
		const phases = (s) =>
			`ui ${ms(s.ui)} · logic ${ms(s.logic)} · apps ${ms(s.apps || 0)} · srk ${ms(s.srk || 0)} · ext ${ms(s.ext)} · open ${ms(s.open || 0)} · fold ${ms(s.fold)} · sync ${ms(s.sync || 0)} · host ${ms(s.host || 0)}`;
		const after = (s) => {
			const parts = s.spans.filter((sp) => sp.name.indexOf("frame.") === 0);
			return `after tick ${ms(s.frame || 0)}` + parts.map((sp) => ` · ${sp.name.slice(6)} ${ms(sp.dur)}`).join("");
		};
		line(d, `worst #${worst.seq} ${ms(worst.total)}  ${phases(worst)}`);
		line(d, `last  #${last.seq} ${ms(last.total)}  ${phases(last)}`);
		line(d, `      ${after(last)}`, "dim");
		line(d, `each bar = one tick · green < 1 ms · amber < ${t.hitch_us / 1000} ms · red >= ${t.hitch_us / 1000} ms`, "dim");
	}

	function drawPerfChart() {
		const canvas = $("perfChart");
		if (!dbg || !fitCanvas(canvas)) return;
		const dpr = canvas.width / Math.max(1, canvas.clientWidth);
		const ctx = canvas.getContext("2d");
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		const w = canvas.clientWidth;
		const h = canvas.clientHeight;
		ctx.clearRect(0, 0, w, h);
		const t = dbg;
		const n = Math.max(1, t.history || 120);
		const scale = Math.max(t.max_us, 2000);
		const bw = w / n;
		const off = n - t.samples.length;
		for (let i = 0; i < t.samples.length; i++) {
			const s = t.samples[i];
			const bh = Math.max(1, (s.total / scale) * (h - 4));
			ctx.fillStyle = s.total >= t.hitch_us ? "#f25454" : s.total >= 1000 ? "#ffb840" : "#33d973";
			ctx.fillRect((off + i) * bw, h - bh, Math.max(1, bw - 0.5), bh);
		}
	}

	function spanColor(name, depth) {
		if (depth === 0) return "#4d566e";
		if (name === "ext.tick") return "#3873cc";
		if (name.indexOf("ext:") === 0) return "#5aa6ff";
		if (name === "debug" || name.indexOf("frame.") === 0) return "#a687ff";
		return "#ffb840";
	}

	function renderFlame() {
		const t = dbg;
		const info = $("flameInfo");
		const list = $("flameList");
		clear(info);
		clear(list);
		if (!t.samples.length) {
			line(info, "no ticks recorded yet", "dim");
			return;
		}
		const s = t.samples[t.samples.length - 1];
		sec(info, "LAST TICK · FLAME");
		line(info, `tick #${s.seq} · ${ms(s.total)}${s.frame ? ` (+${ms(s.frame)} after)` : ""} · ${s.spans.length} span(s) · row = depth · wider = longer`);
		const scale = Math.max(s.total + (s.frame || 0), 100);
		for (const sp of s.spans.slice(0, 16)) {
			const indent = "  ".repeat(sp.depth);
			const pct = ((sp.dur * 100) / scale).toFixed(1) + "%";
			line(list, `${indent}${sp.name}  ${Math.round(sp.dur)} us  ${pct}`, sp.depth === 0 ? "" : "dim");
		}
	}

	function drawFlameChart() {
		const canvas = $("flameChart");
		if (!dbg || !dbg.samples.length || !fitCanvas(canvas)) return;
		const dpr = canvas.width / Math.max(1, canvas.clientWidth);
		const ctx = canvas.getContext("2d");
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		const w = canvas.clientWidth;
		const h = canvas.clientHeight;
		ctx.clearRect(0, 0, w, h);
		const s = dbg.samples[dbg.samples.length - 1];
		const scale = Math.max(s.total + (s.frame || 0), 100);
		const rowH = 19;
		for (const sp of s.spans) {
			if (sp.depth >= 8) continue;
			const x = (sp.start / scale) * w;
			const bw = Math.max(1.5, (sp.dur / scale) * w);
			const y = 4 + sp.depth * rowH;
			ctx.fillStyle = spanColor(sp.name, sp.depth);
			ctx.fillRect(x, y, bw, rowH - 3);
			if (bw > 76) {
				ctx.fillStyle = "#0a0d12";
				ctx.font = '600 11px Consolas, monospace';
				ctx.textBaseline = "top";
				ctx.fillText(`${sp.name} ${Math.round(sp.dur)}us`, x + 4, y + 2);
			}
		}
	}

	function renderCustom() {
		const page = $("customPage");
		clear(page);
		const t = dbg;
		if (!t.metrics.length && !t.notes.length) {
			line(page, "no custom metrics from extensions", "dim");
			line(page, "extensions publish with shrike.debug.metric(section, name, value, unit) and shrike.debug.note(section, text)", "dim");
			return;
		}
		let section = null;
		for (const m of t.metrics) {
			if (section !== m.section) {
				section = m.section;
				sec(page, m.section.toUpperCase());
			}
			line(page, `${m.name}  ${metricText(m)}`);
		}
		if (t.notes.length) {
			sec(page, "NOTES");
			let noteSection = null;
			for (const n of t.notes) {
				const prefix = noteSection === n.section ? "" : ((noteSection = n.section), n.section + ": ");
				line(page, `${prefix}${n.text}`);
			}
		}
	}

	// --- extensions view ---

	function extList() {
		if (dbg && dbg.exts && dbg.exts.length) return dbg.exts;
		const list = (st && st.exts) || [];
		return list.map((e) => ({ name: e.id, version: e.version, error: e.error, degraded: false, last_us: 0, bytes: 0 }));
	}

	function renderExtTable() {
		const tb = $("extTable");
		clear(tb);
		const head = document.createElement("tr");
		for (const h of ["EXTENSION", "STATE", { text: "TICK", num: true }, { text: "BUNDLE", num: true }]) {
			const th = document.createElement("th");
			if (typeof h === "string") th.textContent = h;
			else {
				th.textContent = h.text;
				if (h.num) th.style.textAlign = "right";
			}
			head.appendChild(th);
		}
		tb.appendChild(head);
		const exts = extList();
		if (!exts.length) {
			const tr = document.createElement("tr");
			const td = document.createElement("td");
			td.colSpan = 4;
			td.textContent = "no extensions loaded";
			td.style.color = "#8b96a8";
			tr.appendChild(td);
			tb.appendChild(tr);
			return;
		}
		for (const e of exts) {
			const state = e.error ? ["failed", "bad"] : e.degraded ? ["degraded", "warn"] : ["loaded", "ok"];
			const tr = document.createElement("tr");
			tr.append(
				cell(e.version ? `${e.name} ${e.version}` : e.name),
				cell(state[0], state[1]),
				cell(`${e.last_us} us`, e.last_us > 2000 ? "num bad" : "num"),
				cell(e.bytes ? `${e.bytes} B` : "-", "num")
			);
			tb.appendChild(tr);
			if (e.error) {
				const r2 = document.createElement("tr");
				const td = cell(e.error, "err");
				td.colSpan = 4;
				r2.appendChild(td);
				tb.appendChild(r2);
			}
		}
	}
	function renderExtBadge() {
		const exts = extList();
		const bad = exts.filter((e) => e.error || e.degraded).length;
		const b = $("extBadge");
		b.textContent = bad ? `${bad} bad` : "";
		b.className = "badge" + (bad ? " bad" : "");
	}

	// --- phone apps: one button per shrike.phone.app, a click launches it in
	// the game (POST /api/tap) ---

	let appsShown = "";
	function renderPhoneApps(apps, active) {
		const key = active + "|" + apps.map((a) => a.id + "|" + a.label).join(",");
		if (key === appsShown) return;
		appsShown = key;
		const box = $("phoneApps");
		box.innerHTML = "";
		if (!apps.length) {
			box.textContent = "no phone apps registered";
			return;
		}
		for (const a of apps) {
			const button = document.createElement("button");
			button.textContent = a.label || a.id;
			if (a.id === active) button.className = "on";
			button.onclick = () => post("/api/tap", a.id);
			box.appendChild(button);
		}
	}

	// --- state panel ---

	function renderState(s) {
		// A newer build is being served (the game restarted with another
		// plugin, or this tab is from an older one): reload with the new
		// script instead of keeping the old code alive.
		if (s.js && window.SHRIKE_JS && s.js !== window.SHRIKE_JS) {
			location.reload();
			return;
		}
		st = Object.assign(st || {}, s);
		if (st.tick !== undefined) $("tick").textContent = "tick " + st.tick;
		if (st.mirror !== undefined) mirrorBox.checked = !!st.mirror;
		if (st.preview !== undefined) previewBox.checked = !!st.preview;
		if (st.audio !== undefined) takeoverBox.checked = !!st.audio;
		if (st.apps) renderPhoneApps(st.apps, st.active || "");
		if (st.active !== undefined && phoneAsync) phoneActive = st.active || "";
		updatePhoneState();
		if (st.logs) $("logs").textContent = st.logs.join("\n");
		renderExtBadge();
		if (view === "extensions") renderExtTable();
		renderProbe();
	}

	// --- frame loop ---

	function drawPhonePlaceholder() {
		pctx.setTransform(1, 0, 0, 1, 0, 0);
		pctx.fillStyle = "#15181e";
		pctx.fillRect(0, 0, phoneCanvas.width, phoneCanvas.height);
		pctx.fillStyle = "rgba(139,150,168,0.8)";
		pctx.font = `${Math.max(12, Math.round(phoneCanvas.height * 0.025))}px "Segoe UI", sans-serif`;
		pctx.textAlign = "center";
		pctx.textBaseline = "middle";
		pctx.fillText(phoneActive ? "no screen drawn by " + phoneActive : "no app screen (phone home)", phoneCanvas.width / 2, phoneCanvas.height / 2);
	}

	function frame() {
		if (view === "phone") {
			if (fitCanvas(phoneCanvas)) {
				if (phoneAsync) {
					// The worker's frames: exactly what the game was sent.
					const showing = st && st.active && (st.open || st.preview);
					const src = phoneRaw ? frameCanvas : phoneBitmap;
					if (src && showing) {
						pctx.setTransform(1, 0, 0, 1, 0, 0);
						pctx.imageSmoothingEnabled = true;
						pctx.drawImage(src, 0, 0, phoneCanvas.width, phoneCanvas.height);
						const sx = phoneCanvas.width / phoneSize[0];
						const sy = phoneCanvas.height / phoneSize[1];
						for (const v of videoList) {
							const img = videoImages.get(String(v.id));
							if (img && img.bmp) pctx.drawImage(img.bmp, v.x * sx, v.y * sy, v.w * sx, v.h * sy);
						}
					} else {
						drawPhonePlaceholder();
					}
				} else {
					renderOps(pctx, phoneOps, phoneCanvas.width, phoneCanvas.height, phoneSize[0], phoneSize[1]);
					if (!phoneLive || !phoneOps || !phoneOps.length) drawPhonePlaceholder();
				}
			}
		} else if (view === "overlay") {
			if (fitCanvas(liveCanvas)) renderOps(lctx, liveOps, liveCanvas.width, liveCanvas.height, liveSize[0], liveSize[1]);
		} else if (view === "perf") {
			drawPerfChart();
		} else if (view === "flame") {
			drawFlameChart();
		}
		requestAnimationFrame(frame);
	}

	function setStatus(text, ok) {
		statusEl.textContent = text;
		dotEl.classList.toggle("on", !!ok);
	}

	// --- phone input: clicks on the screen are taps, the pad / keyboard are
	// the app's navigation keys, the text box is typed text. All of it goes to
	// Core through /api/phone/* and reaches the app in the next tick (also
	// while the in-game phone is closed, with the preview switch on) ---

	function updatePhoneState() {
		const el = $("phoneState");
		if (!el) return;
		const where = st && st.open
			? "the in-game phone is open"
			: st && st.preview
				? "the in-game phone is closed: previewing here"
				: "the in-game phone is closed";
		const active = phoneActive ? "app " + phoneActive : "no app screen";
		const how = phoneAsync ? " · worker " + phoneFrameRate + " fps" : phoneLive ? " · live" : "";
		const text = where + " · " + active + how;
		if (el.textContent !== text) el.textContent = text;
	}

	async function post(url, body) {
		try {
			await fetch(url, { method: "POST", body });
		} catch (e) {
			console.warn(url, e);
		}
	}

	async function boot() {
		try {
			const s = await (await fetch("/api/state")).json();
			renderState(s);
		} catch (e) {
			setStatus("not connected", false);
		}
		setAspect(phoneCanvas, 690, 1206);
		setView("phone");
		requestAnimationFrame(frame);
		phoneStream();
	}

	// --- phone stream: the game's phone display ---
	// Two sources, tried in this order (see dev/mod.rs):
	// 1. /phone.frames: the frames the raster worker drew (the async
	//    renderer's output, blended at ~60 Hz between ticks). The page only
	//    shows them. Packets: u32 total, u32 json_len, JSON
	//    (seq, w, h, enc, len, video), then the raw RGBA screen bytes and
	//    the video layer bytes. 404 while the raster worker is off.
	// 2. /phone.stream: the tick's op list, re-drawn here. Packets: u32
	//    total, u32 json_len, JSON (w, h, live, active, ops, images), then
	//    the image bytes it lists. Images travel once per serial; video
	//    frames are JPEG, everything else PNG.

	let phoneAsync = false; // drawing the worker's frames (/phone.frames)
	let phoneBitmap = null; // the newest worker frame
	let phoneBitmapSeq = -1;
	let phoneFrames = 0;
	let phoneFramesAt = 0;
	let phoneFrameRate = 0;

	// The video layers drawn over the screen picture (the screen picture
	// excludes them): id -> { serial, bmp }, and the list as the last packet
	// described it.
	const videoImages = new Map();
	let videoList = [];
	// The screen frame as raw RGBA (enc "raw"): painted into an offscreen
	// canvas of the frame's size, then scaled onto the phone canvas.
	const frameCanvas = document.createElement("canvas");
	const fctx = frameCanvas.getContext("2d");
	let phoneRaw = false;

	function takePhoneFrame(payload) {
		const view2 = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);
		const jsonLen = view2.getUint32(4, true);
		const data = JSON.parse(new TextDecoder().decode(payload.subarray(8, 8 + jsonLen)));
		let at = 8 + jsonLen;
		const bytes = payload.subarray(at, at + data.len);
		at += data.len;
		videoList = data.video || [];
		for (const v of videoList) {
			if (!v.len) continue;
			const vbytes = payload.subarray(at, at + v.len);
			at += v.len;
			const cur = videoImages.get(String(v.id));
			if (cur && cur.serial >= v.serial) continue;
			const vtype = v.enc === "jpg" ? "image/jpeg" : "image/png";
			createImageBitmap(new Blob([vbytes], { type: vtype }))
				.then((bmp) => {
					const prev = videoImages.get(String(v.id));
					if (prev && prev.serial >= v.serial) {
						bmp.close();
						return;
					}
					if (prev && prev.bmp) prev.bmp.close();
					videoImages.set(String(v.id), { serial: v.serial, bmp });
				})
				.catch(() => {});
		}
		if (!videoList.length) {
			for (const img of videoImages.values()) if (img.bmp) img.bmp.close();
			videoImages.clear();
		}
		// The screen picture: a packet that only carries video layers has len 0.
		if (data.len > 0 && data.seq > phoneBitmapSeq) {
			phoneFrames++;
			const now = performance.now();
			if (now - phoneFramesAt >= 1000) {
				phoneFrameRate = Math.round((phoneFrames * 1000) / (now - phoneFramesAt));
				phoneFrames = 0;
				phoneFramesAt = now;
			}
			if (data.w > 0 && data.h > 0) {
				phoneSize = [data.w, data.h];
				setAspect(phoneCanvas, data.w, data.h);
			}
			phoneBitmapSeq = data.seq;
			if (data.enc === "raw" && bytes.length >= data.w * data.h * 4) {
				if (frameCanvas.width !== data.w || frameCanvas.height !== data.h) {
					frameCanvas.width = data.w;
					frameCanvas.height = data.h;
				}
				const rgba = new Uint8ClampedArray(bytes.buffer, bytes.byteOffset, data.w * data.h * 4);
				fctx.putImageData(new ImageData(rgba, data.w, data.h), 0, 0);
				phoneRaw = true;
			} else if (data.enc !== "raw") {
				const type = data.enc === "jpg" ? "image/jpeg" : "image/png";
				createImageBitmap(new Blob([bytes], { type }))
					.then((bmp) => {
						if (data.seq < phoneBitmapSeq) {
							bmp.close();
							return;
						}
						if (phoneBitmap) phoneBitmap.close();
						phoneBitmap = bmp;
						phoneRaw = false;
					})
					.catch(() => {});
			}
			phoneLive = true;
			if (st && st.active !== undefined) phoneActive = st.active || "";
			updatePhoneState();
		}
	}

	function takePhonePacket(payload) {
		const view2 = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);
		const jsonLen = view2.getUint32(4, true);
		const data = JSON.parse(new TextDecoder().decode(payload.subarray(8, 8 + jsonLen)));
		phoneOps = data.ops;
		phoneActive = data.active || "";
		phoneLive = !!data.live;
		updatePhoneState();
		if (data.w > 0 && data.h > 0) {
			phoneSize = [data.w, data.h];
			setAspect(phoneCanvas, data.w, data.h);
		}
		let at = 8 + jsonLen;
		for (const img of data.images || []) {
			takeImage(String(img.id), img.serial, payload.subarray(at, at + img.len), img.enc);
			at += img.len;
		}
	}

	// Reads the chunked packets of either phone stream and hands each to `take`.
	// A packet is up to 3.3 MB (raw RGBA frame): chunks are collected and only
	// joined once a whole packet is there (joining on every chunk copied the
	// growing buffer over and over and kept the main thread busy).
	async function readPhonePackets(body, take) {
		const reader = body.getReader();
		const chunks = [];
		let have = 0;
		let need = -1;
		for (;;) {
			const { value, done } = await reader.read();
			if (done) break;
			if (!value || !value.length) continue;
			chunks.push(value);
			have += value.length;
			for (;;) {
				if (need < 0) {
					if (have < 8) break;
					const head = new Uint8Array(8);
					let got = 0;
					for (const c of chunks) {
						const n = Math.min(c.length, 8 - got);
						head.set(c.subarray(0, n), got);
						got += n;
						if (got >= 8) break;
					}
					need = 8 + new DataView(head.buffer).getUint32(0, true);
				}
				if (have < need) break;
				const pkt = new Uint8Array(need);
				let off = 0;
				while (off < need) {
					const c = chunks[0];
					const n = Math.min(c.length, need - off);
					pkt.set(c.subarray(0, n), off);
					off += n;
					if (n === c.length) chunks.shift();
					else chunks[0] = c.subarray(n);
				}
				have -= need;
				need = -1;
				take(pkt);
			}
		}
	}

	async function phoneStream() {
		for (;;) {
			// 1) The worker's frames: the async renderer's output, as the game got it.
			try {
				const res = await fetch("/phone.frames", { cache: "no-store" });
				if (res.ok && res.body) {
					phoneAsync = true;
					phoneFrames = 0;
					phoneFramesAt = performance.now();
					phoneFrameRate = 0;
					setStatus("connected (worker frames)", true);
					await readPhonePackets(res.body, takePhoneFrame);
				}
			} catch (e) {
				// Fall through to the tick's op stream.
			}
			phoneAsync = false;
			// 2) The tick's op list (fallback): the page re-draws it.
			try {
				const res = await fetch("/phone.stream", { cache: "no-store" });
				if (!res.ok || !res.body) throw new Error("HTTP " + res.status);
				setStatus("connected (op stream)", true);
				await readPhonePackets(res.body, takePhonePacket);
			} catch (e) {
				// The game stopped or the page lost the server: retry shortly.
			}
			setStatus("reconnecting...", false);
			await new Promise((r) => setTimeout(r, 1000));
		}
	}

	const events = new EventSource("/events");
	events.addEventListener("reload", () => location.reload());
	events.addEventListener("state", (ev) => renderState(JSON.parse(ev.data)));
	events.addEventListener("frame", (ev) => {
		const data = JSON.parse(ev.data);
		liveOps = data.ops;
		if (data.w > 0 && data.h > 0) {
			liveSize = [data.w, data.h];
			setAspect(liveCanvas, data.w, data.h);
		}
	});
	events.addEventListener("audio", (ev) => syncAudio(JSON.parse(ev.data)));
	events.addEventListener("debug", (ev) => {
		dbg = JSON.parse(ev.data);
		renderExtBadge();
		renderProbe();
		if (view === "extensions") renderExtTable();
	});

	document.querySelectorAll("#nav button.nav").forEach((b) => {
		b.addEventListener("click", () => setView(b.dataset.view));
	});
	$("probeToggle").onclick = () => post("/api/debug", "toggle");
	$("probeNext").onclick = () => post("/api/debug", "next");
	mirrorBox.onchange = () => post("/api/mirror", mirrorBox.checked ? "on" : "off");
	previewBox.onchange = () => post("/api/preview", previewBox.checked ? "on" : "off");
	phoneCanvas.addEventListener("click", () => {
		// Tap the app screen (apps receive tap counts, not positions).
		post("/api/phone/tap", "1");
		if (phoneCanvas.focus) phoneCanvas.focus();
	});
	document.querySelectorAll("#phonePad button[data-key]").forEach((b) => {
		b.onclick = () => post("/api/phone/key", b.dataset.key);
	});
	$("phoneTextForm").onsubmit = (ev) => {
		ev.preventDefault();
		const input = $("phoneText");
		if (!input.value) return;
		post("/api/phone/text", input.value);
		input.value = "";
	};
	// The keyboard drives the app while the phone view is up: arrows, Enter
	// (accept), Backspace / Escape (back). Typing goes to the text box.
	const PHONE_KEYS = {
		ArrowUp: "up",
		ArrowDown: "down",
		ArrowLeft: "left",
		ArrowRight: "right",
		Enter: "accept",
		Backspace: "back",
		Escape: "back",
	};
	document.addEventListener("keydown", (ev) => {
		if (view !== "phone") return;
		const tag = (ev.target && ev.target.tagName) || "";
		if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
		const key = PHONE_KEYS[ev.key];
		if (!key) return;
		ev.preventDefault();
		post("/api/phone/key", key);
	});
	takeoverBox.onchange = () => {
		// A user gesture: from here on the page may start the audio elements.
		audioUnlocked = takeoverBox.checked || audioUnlocked;
		if (takeoverBox.checked) for (const tr of tracks.values()) tr.el.play().catch(() => {});
		else for (const tr of tracks.values()) tr.el.pause();
		post("/api/audio", takeoverBox.checked ? "on" : "off");
	};
	document.addEventListener("pointerdown", () => {
		audioUnlocked = true;
	});
	$("reload").onclick = () => location.reload();
	$("evalForm").onsubmit = async (ev) => {
		ev.preventDefault();
		const input = $("evalInput");
		const out = $("evalOut");
		try {
			const res = await fetch("/eval", { method: "POST", body: input.value });
			out.textContent = await res.text();
		} catch (e) {
			out.textContent = "error: " + e;
		}
	};

	boot();
})();
