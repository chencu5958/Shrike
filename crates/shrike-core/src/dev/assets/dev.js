// Dev page logic: runs the extension bundles in the browser (against shim.js)
// and mirrors the game frame coming from the dev server over SSE.
(function () {
	const S = globalThis.__shrike;
	const preview = document.getElementById("preview");
	const live = document.getElementById("live");
	const phoneCanvas = document.getElementById("phone");
	const pctx = preview.getContext("2d");
	const lctx = live.getContext("2d");
	const phctx = phoneCanvas.getContext("2d");
	const statusEl = document.getElementById("status");
	const toggle = document.getElementById("toggle");

	let liveOps = null;
	let liveSize = [1280, 720];
	let running = false;

	// --- adaptive sizing: the canvases fill their grid column, keep the game's
	// aspect ratio, and back themselves at device pixel resolution ---

	const DPR_CAP = 2;

	function fitCanvas(canvas) {
		const dpr = Math.min(DPR_CAP, window.devicePixelRatio || 1);
		const w = Math.max(1, Math.round(canvas.clientWidth * dpr));
		const h = Math.max(1, Math.round(canvas.clientHeight * dpr));
		if (canvas.width !== w || canvas.height !== h) {
			canvas.width = w;
			canvas.height = h;
		}
	}

	function setAspect(canvas, w, h) {
		if (w > 0 && h > 0) {
			const ratio = w + " / " + h;
			if (canvas.style.aspectRatio !== ratio) canvas.style.aspectRatio = ratio;
		}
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
			}
		}
		while (clips-- > 0) ctx.restore();
	}

	// --- phone apps: one button per shrike.phone.app, a click is a tile tap ---

	let appsShown = "";
	function renderPhoneApps() {
		const key = S.apps.map((a) => a.id + "|" + a.label).join(",");
		if (key === appsShown) return;
		appsShown = key;
		const box = document.getElementById("phoneApps");
		box.innerHTML = "";
		if (!S.apps.length) {
			box.textContent = "no phone apps registered";
			return;
		}
		for (const a of S.apps) {
			const button = document.createElement("button");
			button.textContent = a.label || a.id;
			button.style.margin = "0 6px 6px 0";
			button.onclick = () => {
				S.open = true;
				toggle.textContent = "Phone: open";
				S.taps[a.id] = (S.taps[a.id] || 0) + 1;
			};
			box.appendChild(button);
		}
	}

	// --- state panel ---

	function renderState(st) {
		const list = document.getElementById("exts");
		list.innerHTML = "";
		for (const e of st.exts) {
			const li = document.createElement("li");
			li.textContent = e.id + " " + e.version + (e.error ? " - FAILED: " + e.error : " - loaded");
			li.className = e.error ? "bad" : "ok";
			list.appendChild(li);
		}
		if (st.tick !== undefined) document.getElementById("tick").textContent = "tick " + st.tick;
		document.getElementById("logs").textContent = (st.logs || []).join("\n");
	}

	// --- frame loop ---

	let last = performance.now();
	function frame(ts) {
		const dt = Math.min(0.1, Math.max(0, (ts - last) / 1000));
		last = ts;
		if (S.ticks.length) globalThis.__shrikeTick(dt);
		fitCanvas(preview);
		fitCanvas(live);
		fitCanvas(phoneCanvas);
		renderOps(pctx, S.ops, preview.width, preview.height, S.vw, S.vh);
		renderOps(lctx, liveOps, live.width, live.height, liveSize[0], liveSize[1]);
		renderOps(phctx, S.glass, phoneCanvas.width, phoneCanvas.height, 690, 1206);
		renderPhoneApps();
		requestAnimationFrame(frame);
	}

	function setStatus(text) {
		statusEl.textContent = text;
	}

	async function boot() {
		let st;
		try {
			st = await (await fetch("/api/state")).json();
		} catch (e) {
			setStatus("not connected");
			return;
		}
		try {
			const bytes = await (await fetch("/shrike_layout.wasm")).arrayBuffer();
			const ex = new WebAssembly.Instance(new WebAssembly.Module(bytes), {}).exports;
			globalThis.__shrikeWasm(ex);
		} catch (e) {
			console.warn("layout wasm failed to load", e);
		}
		renderState(st);
		if (st.viewport[0] > 0 && st.viewport[1] > 0) {
			liveSize = st.viewport;
			S.vw = st.viewport[0];
			S.vh = st.viewport[1];
		}
		setAspect(preview, S.vw, S.vh);
		setAspect(live, liveSize[0], liveSize[1]);
		setAspect(phoneCanvas, 690, 1206);
		for (const e of st.exts) {
			if (e.error) continue;
			await new Promise((resolve) => {
				const script = document.createElement("script");
				script.src = "/ext/" + encodeURIComponent(e.id) + "?t=" + Date.now();
				script.onload = resolve;
				script.onerror = resolve;
				document.head.appendChild(script);
			});
		}
		if (!running) {
			running = true;
			requestAnimationFrame(frame);
		}
	}

	const events = new EventSource("/events");
	events.onopen = () => setStatus("connected");
	events.onerror = () => setStatus("reconnecting...");
	events.addEventListener("reload", () => location.reload());
	events.addEventListener("state", (ev) => renderState(JSON.parse(ev.data)));
	events.addEventListener("frame", (ev) => {
		const data = JSON.parse(ev.data);
		liveOps = data.ops;
		if (data.w > 0 && data.h > 0) {
			liveSize = [data.w, data.h];
			S.vw = data.w;
			S.vh = data.h;
			setAspect(preview, S.vw, S.vh);
			setAspect(live, data.w, data.h);
		}
	});

	toggle.onclick = () => {
		S.open = !S.open;
		toggle.textContent = "Phone: " + (S.open ? "open" : "closed");
	};
	document.getElementById("reload").onclick = () => location.reload();
	document.getElementById("evalForm").onsubmit = async (ev) => {
		ev.preventDefault();
		const input = document.getElementById("evalInput");
		const out = document.getElementById("evalOut");
		try {
			const res = await fetch("/eval", { method: "POST", body: input.value });
			out.textContent = await res.text();
		} catch (e) {
			out.textContent = "error: " + e;
		}
	};

	boot();
})();
