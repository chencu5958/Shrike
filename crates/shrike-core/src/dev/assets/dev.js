// Dev page logic: shows the frames the running game sends (the phone app
// screen over the binary /phone.stream, the overlay over SSE) and drives the
// two dev switches: whether the in-game phone mirrors the app screen, and
// whether the browser takes over the audio.
(function () {
	const phoneCanvas = document.getElementById("phone");
	const liveCanvas = document.getElementById("live");
	const pctx = phoneCanvas.getContext("2d");
	const lctx = liveCanvas.getContext("2d");
	const statusEl = document.getElementById("status");
	const mirrorBox = document.getElementById("mirror");
	const takeoverBox = document.getElementById("takeover");

	let liveOps = null;
	let liveSize = [1280, 720];
	let phoneOps = null;
	let phoneSize = [690, 1206];
	let phoneActive = "";
	let phoneLive = false;
	// The browser may only start audio from a user gesture: unlocked by a
	// click on the takeover switch or anywhere on the page.
	let audioUnlocked = false;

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
		const out = document.getElementById("audio");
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

	// --- phone apps: one button per shrike.phone.app, a click launches it in
	// the game (POST /api/tap) ---

	let appsShown = "";
	function renderPhoneApps(apps, active) {
		const key = active + "|" + apps.map((a) => a.id + "|" + a.label).join(",");
		if (key === appsShown) return;
		appsShown = key;
		const box = document.getElementById("phoneApps");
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
		if (st.mirror !== undefined) mirrorBox.checked = !!st.mirror;
		if (st.audio !== undefined) takeoverBox.checked = !!st.audio;
		if (st.apps) renderPhoneApps(st.apps, st.active || "");
		if (st.logs) document.getElementById("logs").textContent = st.logs.join("\n");
	}

	// --- frame loop ---

	function frame() {
		fitCanvas(liveCanvas);
		fitCanvas(phoneCanvas);
		renderOps(lctx, liveOps, liveCanvas.width, liveCanvas.height, liveSize[0], liveSize[1]);
		renderOps(pctx, phoneOps, phoneCanvas.width, phoneCanvas.height, phoneSize[0], phoneSize[1]);
		if (!phoneLive || !phoneOps || !phoneOps.length) {
			pctx.setTransform(1, 0, 0, 1, 0, 0);
			pctx.fillStyle = "rgba(139,150,168,0.8)";
			pctx.font = `${Math.max(12, Math.round(phoneCanvas.height * 0.025))}px "Segoe UI", sans-serif`;
			pctx.textAlign = "center";
			pctx.textBaseline = "middle";
			pctx.fillText(phoneActive ? "no screen drawn by " + phoneActive : "no app screen (phone home)", phoneCanvas.width / 2, phoneCanvas.height / 2);
		}
		requestAnimationFrame(frame);
	}

	function setStatus(text) {
		statusEl.textContent = text;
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
			const st = await (await fetch("/api/state")).json();
			setAspect(liveCanvas, st.viewport[0], st.viewport[1]);
			renderState(st);
		} catch (e) {
			setStatus("not connected");
		}
		setAspect(phoneCanvas, 690, 1206);
		requestAnimationFrame(frame);
		phoneStream();
	}

	// --- phone stream: the game's phone display at its own tick rate ---
	// /phone.stream is one binary stream of chunked packets (see dev/mod.rs):
	// u32 total, u32 json_len, JSON (w, h, live, active, ops, images), then
	// the image bytes it lists. Images travel once per serial; video frames
	// are JPEG, everything else PNG.

	function takePhonePacket(payload) {
		const view = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);
		const jsonLen = view.getUint32(4, true);
		const data = JSON.parse(new TextDecoder().decode(payload.subarray(8, 8 + jsonLen)));
		phoneOps = data.ops;
		phoneActive = data.active || "";
		phoneLive = !!data.live;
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

	async function phoneStream() {
		for (;;) {
			try {
				const res = await fetch("/phone.stream", { cache: "no-store" });
				if (!res.ok || !res.body) throw new Error("HTTP " + res.status);
				setStatus("connected");
				const reader = res.body.getReader();
				let buf = new Uint8Array(0);
				for (;;) {
					const { value, done } = await reader.read();
					if (done) break;
					if (!value || !value.length) continue;
					const next = new Uint8Array(buf.length + value.length);
					next.set(buf, 0);
					next.set(value, buf.length);
					buf = next;
					let off = 0;
					while (buf.length - off >= 8) {
						const head = new DataView(buf.buffer, buf.byteOffset + off, 8);
						const total = head.getUint32(0, true);
						if (buf.length - off < 8 + total) break;
						takePhonePacket(buf.subarray(off, off + 8 + total));
						off += 8 + total;
					}
					if (off > 0) buf = buf.slice(off);
				}
			} catch (e) {
				// The game stopped or the page lost the server: retry shortly.
			}
			setStatus("reconnecting...");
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

	mirrorBox.onchange = () => post("/api/mirror", mirrorBox.checked ? "on" : "off");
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
