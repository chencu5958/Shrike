/// <reference path="../../../sdk/shrike.d.ts" />
import { textCenterY, textTop } from "@shrike/ui";
import { IME_PAGE, imeCandidates, imePrepare, type Candidate } from "./ime";
export {}; // a module: keeps these names out of the other extensions' global scope
// Shrike Music: the official music player of the phone display (690 x 1206),
// drawn with the imperative shrike.ui.* calls.
//
// No source is built in. The player ships with an empty source list and no
// network allowlist of its own; a source is an HTTP endpoint the user adds
// under 音源 (persisted in shrike.storage.plain, keys `sources` and `active`)
// that implements the Shrike Music Source v1 contract:
//
//   GET {base}/charts                    -> { charts: [{ id, name, desc?, cover? }] }
//   GET {base}/charts/{id}               -> { name?, tracks: [Track] }
//   GET {base}/search?q={word}&limit=30  -> { tracks: [Track] }
//   GET {base}/hot                       -> { words: [string] }   (optional)
//   GET {base}/tracks/{id}               -> Track                (when a list entry has no stream)
//
//   Track = { id, title, artist?, album?, duration?, cover?, stream?, lyrics? }
//
// `id` is a string or a number; `title` is required; `duration` is seconds;
// `cover` / `stream` are http(s) URLs; `lyrics` is LRC text. A list entry may
// leave `stream`, `cover`, `lyrics` and `duration` out: the player then asks
// `GET {base}/tracks/{id}` once when the track is played.
//
// The host is allowed by the package owner in packages/shrike/shrike.ini (the
// manifest declares no net.allow): `net = shrike-music:<host>`.
//
// The stream is downloaded into the package cache (shrike.http.fetch with
// `save`) and played with shrike.phone.audio; covers are decoded with
// shrike.ui.picture. What plays now goes to the app bus as `music.nowPlaying`.
//
// Keys: up / down move, accept chooses (player: pause / play), left goes back
// (root tabs: left / right switch 推荐 / 搜索 / 音源).

type RGBA = [number, number, number, number];

function hex(s: string, a = 1): RGBA {
	const n = parseInt(s.slice(1), 16);
	return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255, a];
}

function alpha(c: RGBA, a: number): RGBA {
	return [c[0], c[1], c[2], a];
}

const WHITE = hex("#ffffff");
const BLACK = hex("#000000");
const RED = hex("#e60026");
const RED_HI = hex("#ff3a4e");
const ERR = hex("#ff6b6b");
const TEXT = hex("#f5f5f7");
const MUTED = hex("#9a9daa");
const DIM = hex("#70737f");
const BG = hex("#0e0e12");
const CARD = hex("#1a1a21");
const CARD_ON = hex("#272733");

function rect(x: number, y: number, w: number, h: number, c: RGBA, r = 0): void {
	if (w <= 0 || h <= 0) return;
	shrike.ui.rect(x, y, w, h, c[0], c[1], c[2], c[3], r);
}

function outline(x: number, y: number, w: number, h: number, c: RGBA, r = 0, t = 1): void {
	shrike.ui.rectOutline(x, y, w, h, c[0], c[1], c[2], c[3], r, t);
}

function grad(x: number, y: number, w: number, h: number, c0: RGBA, c1: RGBA, dir = 1, r = 0): void {
	shrike.ui.gradient(x, y, w, h, c0[0], c0[1], c0[2], c0[3], c1[0], c1[1], c1[2], c1[3], dir, r);
}

/** Text whose CSS line box starts at (x, y). align: 0 left, 1 centre, 2 right. */
function txt(x: number, y: number, s: string, size: number, c: RGBA, align = 0, weight = 0): void {
	shrike.ui.text(x, textTop(y, size), s, size, c[0], c[1], c[2], c[3], align, weight);
}

function txtMax(x: number, y: number, s: string, size: number, c: RGBA, maxW: number, align = 0, weight = 0): void {
	shrike.ui.textMax(x, textTop(y, size), s, size, c[0], c[1], c[2], c[3], align, weight, maxW);
}

/** Text centred on (cx, cy): the line box is centred on the point. */
function txtC(cx: number, cy: number, s: string, size: number, c: RGBA, weight = 0): void {
	shrike.ui.text(cx, textCenterY(cy - size * 0.65, size * 1.3, size), s, size, c[0], c[1], c[2], c[3], 1, weight);
}

function fmt(sec: number): string {
	const s = Math.max(0, Math.floor(sec || 0));
	return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
}

function str(v: unknown): string {
	return v === undefined || v === null ? "" : String(v);
}

// ---------------------------------------------------------------------------
// Identity + sources (shrike.storage.plain: `sources`, `active`)
// ---------------------------------------------------------------------------

const ID = "shrike-music";
const LABEL = "Shrike Music";
const STORE = shrike.storage.plain;

type Source = { name: string; url: string };

/** Configured sources, in the order the user added them. */
let sources: Source[] = [];
/** The URL of the source in use ("" when none). */
let activeUrl = "";
/** The source in use (null when none). */
let active: Source | null = null;
/** Bumped whenever the source in use changes: stale replies are dropped. */
let srcSeq = 0;

/** Host part of an http(s) URL ("" when it is not one). */
function hostOf(url: string): string {
	const m = /^https?:\/\/([^\/?#\s]+)/i.exec(url.trim());
	return m ? m[1].toLowerCase() : "";
}

function cleanUrl(raw: string): string {
	let u = raw.trim();
	while (u.endsWith("/")) u = u.slice(0, -1);
	return u;
}

function persistSources(): void {
	try {
		STORE.set("sources", sources);
	} catch (e) {
		shrike.log("shrike-music: saving sources failed: " + e);
	}
}

function loadSources(): void {
	sources = [];
	activeUrl = "";
	try {
		const list = STORE.get("sources");
		if (Array.isArray(list)) {
			for (let i = 0; i < list.length; i++) {
				const raw = list[i] as { url?: unknown; name?: unknown } | null;
				if (!raw || typeof raw !== "object" || typeof raw.url !== "string") continue;
				const url = cleanUrl(raw.url);
				const host = hostOf(url);
				if (!host) continue;
				let seen = false;
				for (let k = 0; k < sources.length; k++) if (sources[k].url === url) seen = true;
				if (seen) continue;
				const name = typeof raw.name === "string" && raw.name.trim() ? raw.name.trim() : host;
				sources.push({ name, url });
			}
		}
		const act = STORE.get("active");
		if (typeof act === "string") activeUrl = cleanUrl(act);
	} catch (e) {
		shrike.log("shrike-music: stored sources unreadable: " + e);
	}
	useActive();
}

/** Point `active` at the configured source; reset what belonged to the old one. */
function useActive(): void {
	active = null;
	for (let i = 0; i < sources.length; i++) {
		if (sources[i].url === activeUrl) active = sources[i];
	}
	if (!active && sources.length) {
		active = sources[0];
		activeUrl = active.url;
	}
	if (!active) activeUrl = "";
	srcSeq++;
	charts = [];
	chartState = "idle";
	chartErr = "";
	chartCovers = {};
	homeScroll = 0;
	hotWords = [];
	hotState = "idle";
}

/** Stop the track that is playing and forget it (its list belongs to the old source). */
function stopTrack(): void {
	if (player) {
		player.close();
		player = null;
	}
	current = null;
	playIndex = -1;
	playPhase = "idle";
	playNote = "";
	lyric = [];
	lyricFor = "";
	coverPath = "";
	coverFor = "";
	downloadBytes = 0;
	tracks = [];
}

/** Switch the source in use (`url` must be one of `sources`). */
function activateSource(url: string): void {
	if (url === activeUrl && active) return;
	stopTrack();
	activeUrl = url;
	try {
		STORE.set("active", activeUrl);
	} catch (e) {
		shrike.log("shrike-music: saving the active source failed: " + e);
	}
	useActive();
	shrike.log("shrike-music: source -> " + (active ? active.name + " (" + active.url + ")" : "none"));
}

function deleteActive(): void {
	if (!active) return;
	const url = active.url;
	const left: Source[] = [];
	for (let i = 0; i < sources.length; i++) if (sources[i].url !== url) left.push(sources[i]);
	sources = left;
	persistSources();
	stopTrack();
	activeUrl = "";
	try {
		STORE.set("active", "");
	} catch (e) {
		shrike.log("shrike-music: clearing the active source failed: " + e);
	}
	useActive();
}

// ---------------------------------------------------------------------------
// Network: the source contract through shrike.http
// ---------------------------------------------------------------------------

type Track = {
	/** The source's track id (a string, also when the source sent a number). */
	id: string;
	/** Host of the source it came from (part of the cache file names). */
	src: string;
	title: string;
	artist: string;
	album: string;
	/** Seconds (0: unknown). */
	duration: number;
	/** Cover image URL ("" when none). */
	cover: string;
	/** Stream URL ("" when the list entry has none: ask the source). */
	stream: string;
	/** LRC text ("" when none). */
	lyrics: string;
};

type Chart = { id: string; name: string; desc: string; cover: string };

/** What makes one track unique across sources. */
function keyOf(t: Track): string {
	return t.src + "/" + t.id;
}

/** The host of the source in use ("" when none); the shrike.ini grant hint. */
function activeHost(): string {
	const a = active as Source | null;
	return a ? hostOf(a.url) : "";
}

/** A source refusal the user can act on: its host is not granted yet. */
function errText(e: unknown): string {
	const m = e && (e as Error).message ? String((e as Error).message) : String(e);
	if (m.indexOf("network access is not allowed") >= 0 || m.indexOf("net.allow") >= 0) {
		return "主机未放行：在 packages/shrike/shrike.ini 加 net = " + ID + ":" + activeHost();
	}
	return m;
}

/** GET a JSON document from the source in use; `cb(json, err)`. */
function getJson(path: string, cb: (json: any, err: string) => void): void {
	if (!active) {
		cb(null, "未配置音源");
		return;
	}
	shrike.http
		.fetch(active.url + path, { timeoutMs: 15000 })
		.then((r) => {
			if (!r.ok) {
				cb(null, "HTTP " + r.status);
				return;
			}
			let json: any = null;
			try {
				json = r.json();
			} catch (e) {
				cb(null, "返回不是 JSON");
				return;
			}
			cb(json, "");
		})
		.catch((e) => cb(null, errText(e)));
}

/** Bytes of the file being downloaded (for the "buffering" readout). */
let downloadBytes = 0;

/** Download a file into the package cache; `cb(path, err)`. */
function getFile(url: string, name: string, cb: (path: string, err: string) => void): void {
	downloadBytes = 0;
	shrike.http
		.fetch(url, {
			save: name,
			timeoutMs: 60000,
			onProgress: (bytes: number) => {
				downloadBytes = bytes;
			},
		})
		.then((r) => {
			if (r.ok && r.path) cb(r.path, "");
			else cb("", "HTTP " + r.status);
		})
		.catch((e) => cb("", errText(e)));
}

/** Letters, digits, `-` and `_` only: the rest of a cache file name. */
function safe(s: string): string {
	let out = "";
	for (let i = 0; i < s.length && out.length < 40; i++) {
		const c = s.charCodeAt(i);
		if ((c >= 48 && c <= 57) || (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 45 || c === 95) out += s[i];
		else out += "_";
	}
	return out || "x";
}

/** File extension of a URL's path (`mp3` when there is none). */
function extOf(url: string): string {
	const m = /\.([a-zA-Z0-9]{2,5})(?:[?#]|$)/.exec(url);
	return m ? m[1].toLowerCase() : "mp3";
}

/** One Track of a source's JSON; null when it has no id or title. */
function toTrack(raw: any, src: string): Track | null {
	if (!raw || typeof raw !== "object") return null;
	const id = str(raw.id).trim();
	const title = str(raw.title).trim();
	if (!id || !title) return null;
	const dur = Number(raw.duration);
	return {
		id,
		src,
		title,
		artist: str(raw.artist).trim(),
		album: str(raw.album).trim(),
		duration: isFinite(dur) && dur > 0 ? dur : 0,
		cover: str(raw.cover).trim(),
		stream: str(raw.stream).trim(),
		lyrics: str(raw.lyrics),
	};
}

function toTracks(list: any, src: string): Track[] {
	const out: Track[] = [];
	if (!Array.isArray(list)) return out;
	for (let i = 0; i < list.length; i++) {
		const t = toTrack(list[i], src);
		if (t) out.push(t);
	}
	return out;
}

// ---------------------------------------------------------------------------
// Data of the source in use: charts (home), hot words (search), the list
// ---------------------------------------------------------------------------

let charts: Chart[] = [];
let chartState: "idle" | "loading" | "ready" | "failed" = "idle";
let chartErr = "";
/** Downloaded cover of a chart, by chart id ("" while pending or failed). */
let chartCovers: { [id: string]: string } = {};
let homeScroll = 0;

function loadCharts(): void {
	if (!active || chartState === "loading" || chartState === "ready") return;
	const seq = srcSeq;
	const src = hostOf(active.url);
	chartState = "loading";
	chartErr = "";
	getJson("/charts", (j, err) => {
		if (seq !== srcSeq) return;
		if (err) {
			chartState = "failed";
			chartErr = err;
			shrike.log("shrike-music: charts: " + err);
			return;
		}
		const list = j && j.charts;
		charts = [];
		if (Array.isArray(list)) {
			for (let i = 0; i < list.length; i++) {
				const c = list[i];
				if (!c || typeof c !== "object") continue;
				const id = str(c.id).trim();
				if (!id) continue;
				const cover = str(c.cover).trim();
				charts.push({ id, name: str(c.name).trim() || id, desc: str(c.desc).trim(), cover });
				if (cover && chartCovers[id] === undefined) {
					chartCovers[id] = "";
					getFile(cover, "sm-chart-" + safe(src) + "-" + safe(id) + "." + extOf(cover), (path) => {
						if (path && chartCovers[id] !== undefined) chartCovers[id] = path;
					});
				}
			}
		}
		chartState = "ready";
	});
}

let hotWords: string[] = [];
let hotState: "idle" | "loading" | "ready" | "none" = "idle";

function loadHot(): void {
	if (!active || hotState === "loading" || hotState === "ready" || hotState === "none") return;
	const seq = srcSeq;
	hotState = "loading";
	getJson("/hot", (j, err) => {
		if (seq !== srcSeq) return;
		hotWords = [];
		if (!err && j && Array.isArray(j.words)) {
			for (let i = 0; i < j.words.length && hotWords.length < 12; i++) {
				const w = str(j.words[i]).trim();
				if (w) hotWords.push(w);
			}
		}
		hotState = hotWords.length ? "ready" : "none";
	});
}

/** What the search box holds: typed on the keyboard (`shrike.phone.text`). */
let query = "";
/** Input mode of the search box: pinyin (Chinese) or plain English letters.
 * A lone Shift tap switches it (the host sends that as "\u{1}"). */
let zhMode = true;
/** Pinyin being composed in the search box (lower-case letters) + its candidates. */
let comp = "";
let cands: Candidate[] = [];
let page = 0;

function setComp(s: string): void {
	comp = s.slice(0, 32);
	page = 0;
	cands = imeCandidates(comp);
}

/** Take candidate `i` of the list: append its text; unused letters stay composing. */
function pickCandidate(i: number): void {
	const c = cands[i];
	if (!c) return;
	query = (query + c.text).slice(0, 40);
	const rest = comp.slice(c.consume);
	page = 0;
	comp = rest;
	cands = imeCandidates(comp);
}

/** Forget the composition (leaving the tab, or after accepting the field). */
function clearComp(): void {
	comp = "";
	cands = [];
	page = 0;
}

/**
 * One typed character for the search box, with the pinyin IME in front:
 *   a-z compose pinyin; 1-9 pick a candidate; Space picks the first one
 *   (or commits the letters as they are); Backspace edits the composition,
 *   then the text; other printable characters (digits, punctuation) are
 *   typed straight into the text once nothing is composing.
 */
function handleTyping(typed: string): void {
	for (let i = 0; i < typed.length; i++) {
		const ch = typed[i];
		if (ch === "\u{1}") {
			// A lone Shift tap: switch pinyin <-> English. Letters still composing
			// are committed as they are.
			if (comp) {
				query = (query + comp).slice(0, 40);
				clearComp();
			}
			zhMode = !zhMode;
			continue;
		}
		if (ch === "\b") {
			if (comp) setComp(comp.slice(0, -1));
			else query = query.slice(0, -1);
			continue;
		}
		if (comp) {
			if (ch >= "1" && ch <= "9") {
				pickCandidate(page * IME_PAGE + (ch.charCodeAt(0) - 49));
				continue;
			}
			if (ch === " ") {
				if (cands.length) pickCandidate(page * IME_PAGE);
				else {
					query = (query + comp).slice(0, 40);
					clearComp();
				}
				continue;
			}
		} else if (ch === " ") {
			if (query.length < 40) query += " ";
			continue;
		}
		if ((ch >= "a" && ch <= "z") || (ch >= "A" && ch <= "Z")) {
			if (zhMode) setComp(comp + ch.toLowerCase());
			else if (query.length < 40) query += ch;
			continue;
		}
		if (ch >= " " && ch <= "~" && query.length < 40) query += ch;
	}
}

// The list view (a chart's tracks or search results).
let listTitle = "";
let listKind: "chart" | "search" = "chart";
let listArg = "";
let listParent: "home" | "search" = "home";
let listNote = "";
let listFailed = false;
let tracks: Track[] = [];
let cursor = 0;
let scroll = 0;

function openChart(c: Chart): void {
	view = "list";
	listParent = "home";
	listKind = "chart";
	listArg = c.id;
	listTitle = c.name;
	tracks = [];
	cursor = 0;
	scroll = 0;
	listFailed = false;
	listNote = "加载歌单中…";
	const seq = srcSeq;
	const src = hostOf(active ? active.url : "");
	getJson("/charts/" + encodeURIComponent(c.id), (j, err) => {
		if (seq !== srcSeq) return;
		if (err) {
			listNote = "加载失败：" + err;
			listFailed = true;
			return;
		}
		if (j && str(j.name).trim()) listTitle = str(j.name).trim();
		const out = toTracks(j && j.tracks, src);
		tracks = out;
		listNote = out.length ? "" : "歌单是空的";
		shrike.log("shrike-music: chart " + listTitle + " -> " + out.length + " track(s)");
	});
}

function runSearch(word: string): void {
	view = "list";
	listParent = "search";
	listKind = "search";
	listArg = word;
	listTitle = "搜索 · " + word;
	tracks = [];
	cursor = 0;
	scroll = 0;
	listFailed = false;
	listNote = "搜索中…";
	const seq = srcSeq;
	const src = hostOf(active ? active.url : "");
	getJson("/search?q=" + encodeURIComponent(word) + "&limit=30", (j, err) => {
		if (seq !== srcSeq) return;
		if (err) {
			listNote = "搜索失败：" + err;
			listFailed = true;
			return;
		}
		const out = toTracks(j && j.tracks, src);
		tracks = out;
		listNote = out.length ? "" : "没有找到歌曲";
		shrike.log("shrike-music: search " + word + " -> " + out.length + " track(s)");
	});
}

function retryList(): void {
	if (listKind === "chart") {
		// the chart id is still in listArg; its name is the title
		const c: Chart = { id: listArg, name: listTitle, desc: "", cover: "" };
		openChart(c);
	} else runSearch(listArg);
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

type LyricLine = { t: number; text: string };
type PlayPhase = "idle" | "resolve" | "download" | "playing" | "error";
type View = "home" | "search" | "list" | "player" | "sources" | "add";

let view: View = "home";
/** Where the player page was opened from: back from it returns there. */
let playerFrom: "list" | "home" = "list";

let current: Track | null = null;
let playIndex = -1;
let playPhase: PlayPhase = "idle";
/** The open track (null when none); its clock and controls live on the handle. */
let player: AudioHandle | null = null;
let playNote = "";
let lyric: LyricLine[] = [];
/** `keyOf` of the track the lyrics belong to ("" while unknown). */
let lyricFor = "";
let coverPath = "";
/** `keyOf` of the track the cover file belongs to. */
let coverFor = "";

function parseLrc(text: string): LyricLine[] {
	const out: LyricLine[] = [];
	const lines = text.split("\n");
	for (let i = 0; i < lines.length; i++) {
		let rest = lines[i];
		const times: number[] = [];
		while (true) {
			const m = /^\[(\d+):(\d+(?:\.\d+)?)\]/.exec(rest);
			if (!m) break;
			times.push(parseInt(m[1], 10) * 60 + parseFloat(m[2]));
			rest = rest.slice(m[0].length);
		}
		rest = rest.trim();
		if (!times.length || !rest) continue;
		for (let k = 0; k < times.length; k++) out.push({ t: times[k], text: rest });
	}
	out.sort((a, b) => a.t - b.t);
	return out;
}

function loadCover(t: Track): void {
	if (!t.cover) return;
	getFile(t.cover, "sm-cover-" + safe(keyOf(t)) + "." + extOf(t.cover), (path) => {
		if (path && current && keyOf(current) === keyOf(t)) {
			coverPath = path;
			coverFor = keyOf(t);
		}
	});
}

function failPlay(note: string): void {
	playPhase = "error";
	playNote = note;
	shrike.log("shrike-music: " + note);
}

function startDownload(t: Track, url: string): void {
	playPhase = "download";
	playNote = "缓冲中…";
	const name = "sm-" + safe(t.src) + "-" + safe(t.id) + "." + extOf(url);
	getFile(url, name, (path, err) => {
		if (!current || keyOf(current) !== keyOf(t)) return;
		if (err) {
			failPlay("下载失败：" + err);
			return;
		}
		const handle = shrike.phone.audio("track", path);
		if (handle) {
			player = handle;
			playPhase = "playing";
			playNote = "";
			shrike.log("shrike-music: playing " + t.title + " (" + Math.round(handle.duration) + " s)");
		} else {
			failPlay("音频解码失败");
		}
	});
}

/** A list entry without `stream`: ask the source's track detail, then play. */
function resolveAndPlay(t: Track): void {
	if (t.stream) {
		startDownload(t, t.stream);
		return;
	}
	const seq = srcSeq;
	getJson("/tracks/" + encodeURIComponent(t.id), (j, err) => {
		if (seq !== srcSeq || !current || keyOf(current) !== keyOf(t)) return;
		if (err) {
			failPlay("无法解析播放地址：" + err);
			return;
		}
		const d = toTrack(j, t.src);
		if (d) {
			if (!t.artist && d.artist) t.artist = d.artist;
			if (!t.album && d.album) t.album = d.album;
			if (!t.duration && d.duration) t.duration = d.duration;
			if (!t.cover && d.cover) {
				t.cover = d.cover;
				loadCover(t);
			}
			if (!t.lyrics && d.lyrics) {
				t.lyrics = d.lyrics;
				lyric = parseLrc(d.lyrics);
				lyricFor = keyOf(t);
			}
			if (d.stream) t.stream = d.stream;
		}
		if (!t.stream) {
			failPlay("该音源没有提供播放地址");
			return;
		}
		startDownload(t, t.stream);
	});
}

function playAt(i: number): void {
	if (i < 0 || i >= tracks.length) return;
	const t = tracks[i];
	playIndex = i;
	current = t;
	view = "player";
	playerFrom = "list";
	playPhase = "resolve";
	playNote = "解析音源…";
	lyric = [];
	lyricFor = "";
	coverPath = "";
	coverFor = "";
	if (player) {
		player.close();
		player = null;
	}
	shrike.log("shrike-music: play " + t.title + " - " + t.artist + " (" + keyOf(t) + ")");
	if (t.lyrics) {
		lyric = parseLrc(t.lyrics);
		lyricFor = keyOf(t);
	}
	if (t.cover) loadCover(t);
	resolveAndPlay(t);
}

function nextTrack(step: number): void {
	if (!tracks.length) return;
	// Coming from the home tab's mini player, back still returns to home.
	const from = playerFrom;
	playAt((playIndex + step + tracks.length) % tracks.length);
	playerFrom = from;
}

// ---------------------------------------------------------------------------
// The add-source form
// ---------------------------------------------------------------------------

let addUrl = "";
let addErr = "";

/** Typed characters for the address box: plain ASCII, no pinyin IME. */
function handleAddTyping(typed: string): void {
	for (let i = 0; i < typed.length; i++) {
		const ch = typed[i];
		if (ch === "\u{1}") continue; // a lone Shift tap is not text
		if (ch === "\b") {
			addUrl = addUrl.slice(0, -1);
			addErr = "";
			continue;
		}
		if (ch >= " " && ch <= "~" && addUrl.length < 200) {
			addUrl += ch;
			addErr = "";
		}
	}
}

function saveSource(): void {
	const url = cleanUrl(addUrl);
	if (!/^https?:\/\/[^\/\s?#]+/i.test(url)) {
		addErr = "地址需以 http:// 或 https:// 开头";
		return;
	}
	let found = -1;
	for (let i = 0; i < sources.length; i++) if (sources[i].url === url) found = i;
	if (found < 0) {
		sources.push({ name: hostOf(url), url });
		found = sources.length - 1;
		persistSources();
	}
	activateSource(url);
	view = "sources";
	srcCursor = found;
	addUrl = "";
	addErr = "";
}

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

/** Root tabs: 推荐 / 搜索 / 音源 (left / right switch between them). */
const TABS: { id: "home" | "search" | "sources"; label: string }[] = [
	{ id: "home", label: "推荐" },
	{ id: "search", label: "搜索" },
	{ id: "sources", label: "音源" },
];

function gotoRoot(tab: "home" | "search" | "sources"): void {
	view = tab;
	clearComp();
	if (tab === "home") {
		cursor = 0;
		loadCharts();
	} else if (tab === "search") {
		cursor = 0;
		imePrepare();
		loadHot();
	} else {
		srcCursor = 0;
	}
}

function cycleTab(dir: number): void {
	let i = 0;
	for (let k = 0; k < TABS.length; k++) if (TABS[k].id === view) i = k;
	gotoRoot(TABS[(i + dir + TABS.length) % TABS.length].id);
}

/** Entries of the home tab: charts, then the mini player (or the empty state). */
function homeCount(): number {
	if (!active) return 1;
	if (chartState === "failed") return 1;
	if (chartState !== "ready") return 0;
	return charts.length + (current ? 1 : 0);
}

let srcCursor = 0;

function srcCount(): number {
	return sources.length + 1 + (sources.length ? 1 : 0);
}

function onKeys(keys: string[]): void {
	for (let k = 0; k < keys.length; k++) {
		const key = keys[k];
		if (view === "home") {
			if (key === "left" || key === "right") {
				cycleTab(key === "left" ? -1 : 1);
				continue;
			}
			const n = homeCount();
			if (n <= 0) continue;
			if (cursor >= n) cursor = n - 1;
			if (key === "up") cursor = (cursor + n - 1) % n;
			else if (key === "down") cursor = (cursor + 1) % n;
			else if (key === "accept") {
				if (!active) gotoRoot("sources");
				else if (chartState === "failed") {
					chartState = "idle";
					loadCharts();
				} else if (cursor < charts.length) openChart(charts[cursor]);
				else if (current) {
					view = "player";
					playerFrom = "home";
				}
			}
		} else if (view === "search") {
			if (!active) {
				if (key === "left" || key === "right") cycleTab(key === "left" ? -1 : 1);
				else if (key === "accept") gotoRoot("sources");
				continue;
			}
			const n = hotWords.length;
			const pages = Math.max(1, Math.ceil(cands.length / IME_PAGE));
			if (key === "up" && n && !comp) cursor = (cursor + n - 1) % n;
			else if (key === "down" && n && !comp) cursor = (cursor + 1) % n;
			else if (key === "left" && comp) {
				if (page > 0) page--;
			} else if (key === "right" && comp) {
				if (page + 1 < pages) page++;
			} else if (key === "left" || key === "right") {
				cycleTab(key === "left" ? -1 : 1);
			} else if (key === "accept") {
				if (comp) {
					if (cands.length) pickCandidate(page * IME_PAGE);
					if (comp) {
						// Letters with no candidate left over: commit them raw.
						query = (query + comp).slice(0, 40);
						clearComp();
					}
				}
				if (query) runSearch(query);
				else if (n) {
					query = hotWords[cursor % n];
					runSearch(query);
				} else loadHot();
			}
		} else if (view === "list") {
			const n = tracks.length;
			if (key === "up" && n) cursor = (cursor + n - 1) % n;
			else if (key === "down" && n) cursor = (cursor + 1) % n;
			else if (key === "left") {
				view = listParent;
				cursor = 0;
			} else if (key === "accept") {
				if (listFailed) retryList();
				else if (n) playAt(cursor);
			}
		} else if (view === "player") {
			if (key === "accept") {
				if (playPhase === "playing") {
					if (player) player.toggle();
				} else if (playPhase === "error") playAt(playIndex);
			} else if (key === "up") nextTrack(-1);
			else if (key === "down") nextTrack(1);
			else if (key === "left") {
				if (playerFrom === "home") {
					view = "home";
					cursor = charts.length;
				} else view = "list";
			}
		} else if (view === "sources") {
			if (key === "left" || key === "right") {
				gotoRoot("home");
				continue;
			}
			const n = srcCount();
			if (key === "up") srcCursor = (srcCursor + n - 1) % n;
			else if (key === "down") srcCursor = (srcCursor + 1) % n;
			else if (key === "accept") {
				if (srcCursor < sources.length) activateSource(sources[srcCursor].url);
				else if (srcCursor === sources.length) {
					view = "add";
					addUrl = "";
					addErr = "";
				} else deleteActive();
			}
		} else if (view === "add") {
			if (key === "accept") saveSource();
			else if (key === "left") {
				view = "sources";
				addErr = "";
			}
		}
	}
}

// ---------------------------------------------------------------------------
// Drawing (690 x 1206 display pixels)
// ---------------------------------------------------------------------------

function pill(x: number, y: number, w: number, h: number, on: boolean, label: string): void {
	rect(x, y, w, h, on ? WHITE : alpha(WHITE, 0.22), h / 2);
	txtC(x + w / 2, y + h / 2, label, 26, on ? hex("#c2001c") : WHITE, 1);
}

function drawRootHeader(w: number, tab: "home" | "search" | "sources"): void {
	grad(0, 0, w, 214, hex("#e8112d"), hex("#a8001c"), 1, 0);
	txt(32, 50, "Shrike Music", 42, WHITE, 0, 2);
	const tabW = 96;
	const tabH = 54;
	const gap = 10;
	const ty = 76;
	const total = TABS.length * tabW + (TABS.length - 1) * gap;
	const x0 = w - 32 - total;
	const sub = active ? "音源 · " + active.name : "标准音乐播放器 · 未配置音源";
	txtMax(32, 110, sub, 20, alpha(WHITE, 0.8), x0 - 44, 0, 0);
	for (let i = 0; i < TABS.length; i++) {
		pill(x0 + i * (tabW + gap), ty, tabW, tabH, TABS[i].id === tab, TABS[i].label);
	}
}

/** A double note drawn from shapes (the font subset has no music glyphs). */
function drawNote(cx: number, cy: number, s: number, c: RGBA): void {
	// heads
	rect(cx - s * 0.62, cy + s * 0.42, s * 0.46, s * 0.34, c, s * 0.17);
	rect(cx + s * 0.02, cy + s * 0.22, s * 0.46, s * 0.34, c, s * 0.17);
	// stems
	rect(cx - s * 0.32, cy - s * 0.5, s * 0.09, s * 1.02, c, 2);
	rect(cx + s * 0.32, cy - s * 0.7, s * 0.09, s * 1.02, c, 2);
	// beam
	rect(cx - s * 0.36, cy - s * 0.62, s * 0.78, s * 0.16, c, 2);
}

/** The empty state: no source configured. `cursor === 0` frames the entry. */
function drawNoSource(w: number, height: number): void {
	const y = 290;
	const h = 470;
	rect(24, y, w - 48, h, CARD, 32);
	outline(24, y, w - 48, h, alpha(WHITE, 0.08), 32, 2);
	rect(w / 2 - 62, y + 44, 124, 124, alpha(RED, 0.16), 62);
	drawNote(w / 2, y + 106, 62, RED_HI);
	txtC(w / 2, y + 214, "未配置音源", 40, TEXT, 2);
	txtMax(w / 2, y + 280, "Shrike Music 不内置任何音源，也不预置任何在线服务。", 24, MUTED, w - 120, 1, 0);
	txtMax(w / 2, y + 322, "在「音源」里添加一个符合 Shrike Music Source v1 的地址即可开始播放。", 24, MUTED, w - 120, 1, 0);
	const on = cursor === 0;
	const by = y + 372;
	rect(120, by, w - 240, 72, on ? RED : alpha(WHITE, 0.1), 36);
	if (on) outline(120, by, w - 240, 72, RED_HI, 36, 3);
	txtC(w / 2, by + 36, "打开音源设置", 28, WHITE, 1);
}

function drawHome(w: number, height: number): void {
	drawRootHeader(w, "home");
	if (!active) {
		drawNoSource(w, height);
		return;
	}
	txt(36, 234, "推荐歌单", 32, TEXT, 0, 2);
	txt(w - 36, 242, current ? "上下选择 · 下到播放条看正在播放" : "上下选择 · 确认打开", 21, DIM, 2, 0);
	const top = 296;
	const rowH = 186;
	const gap = 18;
	if (chartState === "failed") {
		const y = top;
		const on = cursor === 0;
		rect(24, y, w - 48, rowH, on ? CARD_ON : CARD, 28);
		if (on) outline(24, y, w - 48, rowH, RED, 28, 3);
		txtMax(48, y + 26, "推荐加载失败", 34, TEXT, w - 96, 0, 2);
		txtMax(48, y + 86, chartErr, 22, MUTED, w - 96, 0, 0);
		txtMax(48, y + 130, on ? "确认 重试" : " ", 21, on ? RED_HI : DIM, w - 96, 0, on ? 1 : 0);
	} else if (chartState !== "ready") {
		txtC(w / 2, top + 140, "加载推荐中…", 26, MUTED);
	} else if (!charts.length) {
		txtC(w / 2, top + 140, "该音源没有推荐歌单", 26, MUTED);
	} else {
		const mini = current ? 118 : 0;
		const bottom = height - mini - 8;
		const visible = Math.max(1, Math.floor((bottom - top) / (rowH + gap)));
		if (cursor < charts.length) {
			if (cursor < homeScroll) homeScroll = cursor;
			if (cursor >= homeScroll + visible) homeScroll = cursor - visible + 1;
		}
		if (homeScroll > Math.max(0, charts.length - visible)) homeScroll = Math.max(0, charts.length - visible);
		if (homeScroll < 0) homeScroll = 0;
		for (let r = 0; r < visible; r++) {
			const i = homeScroll + r;
			if (i >= charts.length) break;
			const c = charts[i];
			const y = top + r * (rowH + gap);
			const on = i === cursor;
			rect(24, y, w - 48, rowH, on ? CARD_ON : CARD, 28);
			if (on) outline(24, y, w - 48, rowH, RED, 28, 3);
			const cx = 44;
			const cy = y + 16;
			const cs = 154;
			const path = chartCovers[c.id];
			if (path) {
				shrike.ui.picture("chart-" + safe(c.id), path, cx, cy, cs, cs, 1, 256);
			} else {
				grad(cx, cy, cs, cs, hex("#3a3a48"), hex("#1f1f2a"), 1, 20);
				txtC(cx + cs / 2, cy + cs / 2, "TOP", 30, alpha(WHITE, 0.35), 2);
			}
			txtMax(222, y + 26, c.name, 36, TEXT, 370, 0, 2);
			txtMax(222, y + 92, c.desc || " ", 22, MUTED, 370, 0, 0);
			txtMax(222, y + 136, on ? "确认 打开 >" : " ", 21, on ? RED_HI : DIM, 370, 0, on ? 1 : 0);
		}
	}
	if (current && cursor >= charts.length) {
		// The mini player is the selected entry: frame it.
		outline(12, height - 126, w - 24, 122, RED, 24, 3);
		txt(w - 36, height - 118, "确认 打开播放页 >", 20, RED_HI, 2, 1);
	}
}

function drawSearch(w: number, height: number): void {
	drawRootHeader(w, "search");
	if (!active) {
		drawNoSource(w, height);
		return;
	}
	// The search box: type on the keyboard (letters / digits / space,
	// Backspace deletes, Enter searches).
	const bx = 24;
	const by = 234;
	const bw = w - 48;
	const bh = 88;
	rect(bx, by, bw, bh, hex("#1e1e27"), 44);
	outline(bx, by, bw, bh, query || comp ? RED : alpha(WHITE, 0.1), 44, 2);
	const badgeX = bx + bw - 190; // the 中/英 mode badge, between the text and 搜索
	rect(badgeX, by + 22, 52, 44, zhMode ? RED : alpha(WHITE, 0.16), 12);
	txtC(badgeX + 26, by + 44, zhMode ? "中" : "英", 24, WHITE, 1);
	if (query || comp) {
		// Committed text in white, the pinyin being composed in red after it.
		const maxW = bw - 250;
		const wq = query ? shrike.ui.measureText(query, 32, 1) : 0;
		const wc = comp ? shrike.ui.measureText(comp, 32, 1) : 0;
		if (wq + wc <= maxW) {
			if (query) txt(bx + 38, by + 26, query, 32, WHITE, 0, 1);
			if (comp) txt(bx + 38 + wq, by + 28, comp, 30, RED_HI, 0, 1);
			// caret
			rect(bx + 42 + wq + wc, by + 24, 3, 40, alpha(WHITE, 0.8), 1);
		} else {
			txtMax(bx + 38, by + 26, query + comp, 32, WHITE, maxW, 0, 1);
		}
	} else {
		txtMax(bx + 38, by + 28, "拼音输入 · Shift 中/英 · 空格 选字 · 数字 选词", 22, DIM, bw - 250, 0, 0);
	}
	rect(bx + bw - 132, by + 16, 112, 56, RED, 28);
	txtC(bx + bw - 76, by + 44, "搜索", 24, WHITE, 1);

	txt(36, 348, "热门搜索", 30, TEXT, 0, 2);
	txt(w - 36, 356, "上下选词 · 确认搜索", 20, DIM, 2, 0);
	if (!hotWords.length) {
		const note =
			hotState === "loading" ? "加载热搜中…" : hotState === "none" ? "该音源没有热搜词 · 直接输入关键词搜索" : "加载热搜中…";
		txtC(w / 2, 480, note, 26, MUTED);
	} else {
		const top = 404;
		const rowH = 62;
		for (let i = 0; i < hotWords.length; i++) {
			const y = top + i * rowH;
			if (y + rowH > height - 20) break;
			const on = i === cursor;
			if (on && !query && !comp) rect(24, y, w - 48, rowH - 8, CARD_ON, 20);
			txt(52, y + 8, String(i + 1), 26, i < 3 ? RED_HI : DIM, 0, 2);
			txtMax(112, y + 10, hotWords[i], 28, on ? WHITE : hex("#d6d8e0"), w - 112 - 36, 0, on ? 2 : 0);
		}
	}
	// The IME candidate bar floats over the hot list while pinyin composes.
	if (comp) drawIme(bx, by + bh + 8, bw);
}

/** Candidate bar: composition + numbered candidates (5 per row, 9 per page). */
function drawIme(x: number, y: number, wi: number): void {
	const total = cands.length;
	const pages = Math.max(1, Math.ceil(total / IME_PAGE));
	const shown = Math.max(0, Math.min(IME_PAGE, total - page * IME_PAGE));
	const rows = Math.max(1, Math.ceil(shown / 5));
	const h = 56 + rows * 48 + 10;
	rect(x, y, wi, h, hex("#1d1d27"), 24);
	outline(x, y, wi, h, RED, 24, 2);
	txt(x + 24, y + 14, comp, 28, RED_HI, 0, 1);
	const cw = shrike.ui.measureText(comp, 28, 1);
	txtMax(x + 24 + cw + 16, y + 19, "第 " + (page + 1) + "/" + pages + " 页 · 1-9 选词 · 空格 首词 · ←→ 翻页", 19, DIM, wi - 48 - cw - 16, 0, 0);
	const colW = (wi - 48) / 5;
	for (let j = 0; j < shown; j++) {
		const idx = page * IME_PAGE + j;
		const col = j % 5;
		const row = Math.floor(j / 5);
		const cx = x + 24 + col * colW;
		const cy = y + 58 + row * 48;
		txtMax(cx, cy, j + 1 + " " + cands[idx].text, 28, j === 0 ? WHITE : hex("#d6d8e0"), colW - 10, 0, j === 0 ? 2 : 0);
	}
}

function drawList(w: number, height: number): void {
	grad(0, 0, w, 160, hex("#e8112d"), hex("#a8001c"), 1, 0);
	rect(30, 28, 132, 58, alpha(BLACK, 0.28), 29);
	txtC(96, 57, "< 返回", 26, WHITE, 1);
	txtMax(180, 34, listTitle, 34, WHITE, w - 180 - 24, 0, 2);
	txt(180, 98, "确认 播放 · 上下 选择 · 左 返回", 21, alpha(WHITE, 0.8), 0, 0);

	const mini = current ? 118 : 0;
	const top = 176;
	const bottom = height - mini - 8;
	const rowH = 112;
	const n = Math.max(1, Math.floor((bottom - top) / rowH));
	const total = tracks.length;
	if (total === 0) {
		txtC(w / 2, top + 160, listNote || "加载中…", 26, MUTED);
		return;
	}
	if (cursor < 0) cursor = 0;
	if (cursor >= total) cursor = total - 1;
	if (cursor < scroll) scroll = cursor;
	if (cursor >= scroll + n) scroll = cursor - n + 1;
	if (scroll > Math.max(0, total - n)) scroll = Math.max(0, total - n);
	if (scroll < 0) scroll = 0;

	for (let r = 0; r < n; r++) {
		const i = scroll + r;
		if (i >= total) break;
		const t = tracks[i];
		const y = top + r * rowH;
		const on = i === cursor;
		const playing = current !== null && keyOf(current) === keyOf(t);
		if (on) rect(16, y + 4, w - 32, rowH - 10, CARD_ON, 22);
		txt(46, y + 32, String(i + 1), 28, on ? WHITE : DIM, 0, on ? 2 : 0);
		txtMax(108, y + 18, t.title, 30, playing ? RED_HI : TEXT, 400, 0, 1);
		txtMax(108, y + 62, t.artist + (t.album ? " · " + t.album : ""), 22, MUTED, 420, 0, 0);
		if (t.duration > 0) txt(w - 30, y + 32, fmt(t.duration), 22, MUTED, 2, 0);
	}
	// scroll hint
	if (total > n) {
		const more = scroll + n < total ? "▼ 更多" : "";
		const less = scroll > 0 ? "▲ 上面还有" : "";
		txt(36, bottom + 6, less, 18, DIM, 0);
		txt(w - 36, bottom + 6, more, 18, DIM, 2);
	}
}

function drawLyric(w: number, pos: number, y0: number): void {
	if (!lyric.length) {
		const loading = current !== null && playPhase === "resolve";
		txtC(w / 2, y0 + 70, loading ? "歌词加载中…" : "暂无歌词", 24, DIM);
		return;
	}
	let idx = 0;
	for (let i = 0; i < lyric.length; i++) {
		if (lyric[i].t <= pos + 0.2) idx = i;
		else break;
	}
	const rows = [idx - 1, idx, idx + 1, idx + 2];
	for (let k = 0; k < rows.length; k++) {
		const i = rows[k];
		if (i < 0 || i >= lyric.length) continue;
		const cur = i === idx;
		txtMax(w / 2, y0 + k * 42, lyric[i].text, cur ? 30 : 24, cur ? WHITE : alpha(MUTED, 0.8), w - 80, 1, cur ? 2 : 0);
	}
}

function drawSpectrum(w: number, y: number): void {
	const n = 28;
	const bands = player ? player.bands(n) : [];
	const gap = 6;
	const bw = (w - 88 - gap * (n - 1)) / n;
	const hmax = 90;
	for (let i = 0; i < n; i++) {
		const v = bands && bands.length > i ? Math.max(0, Math.min(1, bands[i])) : 0;
		const h = Math.max(4, Math.round(v * hmax));
		const t = i / (n - 1);
		const c: RGBA = [0.95 - 0.12 * t, 0.24 + 0.12 * t, 0.34 + 0.3 * t, 0.95];
		rect(44 + i * (bw + gap), y + hmax - h, bw, h, c, 3);
	}
}

function drawPlayer(w: number, height: number): void {
	grad(0, 0, w, height, hex("#3d0a14"), hex("#0c0c10"), 1, 0);
	rect(30, 28, 132, 58, alpha(BLACK, 0.3), 29);
	txtC(96, 57, "< 返回", 26, WHITE, 1);
	txtC(w / 2, 57, "正在播放", 26, alpha(WHITE, 0.85), 1);
	const t = current;
	if (!t) {
		txtC(w / 2, 600, "没有正在播放的歌曲", 28, MUTED);
		return;
	}
	const cs = 460;
	const cx = (w - cs) / 2;
	const cy = 104;
	if (coverPath && coverFor === keyOf(t)) {
		shrike.ui.picture("cover-main", coverPath, cx, cy, cs, cs, 1, 512);
		outline(cx, cy, cs, cs, alpha(WHITE, 0.12), 0, 2);
	} else {
		grad(cx, cy, cs, cs, hex("#5b1626"), hex("#1c1c26"), 1, 26);
		drawNote(cx + cs / 2, cy + cs / 2, 120, alpha(WHITE, 0.3));
	}

	txtMax(w / 2, 592, t.title, 40, WHITE, w - 80, 1, 2);
	txtMax(w / 2, 652, t.artist, 26, hex("#c3c6d2"), w - 80, 1, 0);
	txtMax(w / 2, 692, t.album, 21, DIM, w - 80, 1, 0);

	const st = player ? player.state() : null;
	const pos = st ? st.position : 0;
	const dur = st && st.duration > 0 ? st.duration : t.duration;
	const ratio = dur > 0 ? Math.max(0, Math.min(1, pos / dur)) : 0;
	const bx = 44;
	const bw = w - 88;
	const by = 748;
	const bh = 8;
	rect(bx, by, bw, bh, hex("#33333d"), 4);
	rect(bx, by, Math.max(0, bw * ratio), bh, RED_HI, 4);
	rect(bx + bw * ratio - 8, by - 4, 16, 16, WHITE, 8);
	txt(bx, by + 22, fmt(pos), 22, MUTED, 0, 0);
	txt(bx + bw, by + 22, fmt(dur), 22, MUTED, 2, 0);

	let status = "";
	if (playPhase === "resolve") status = playNote;
	else if (playPhase === "download") {
		status = "缓冲中… " + (downloadBytes / 1048576).toFixed(1) + " MB";
	} else if (playPhase === "error") status = playNote;
	if (status) txtC(w / 2, 826, status, 24, playPhase === "error" ? ERR : MUTED, 0);

	drawLyric(w, pos, 862);
	drawSpectrum(w, 1052);
	txtC(w / 2, height - 34, "确认 暂停/播放 · 上下 上一首/下一首 · 左 返回", 21, DIM, 0);
}

function drawMini(w: number, height: number): void {
	const t = current;
	if (!t) return;
	const h = 118;
	const y = height - h;
	grad(0, y, w, h, hex("#20202a"), hex("#15151c"), 1, 0);
	rect(0, y, w, 2, alpha(WHITE, 0.06));
	const cs = 78;
	if (coverPath && coverFor === keyOf(t)) shrike.ui.picture("cover-mini", coverPath, 22, y + 20, cs, cs, 1, 128);
	else {
		grad(22, y + 20, cs, cs, hex("#5b1626"), hex("#1c1c26"), 1, 14);
		drawNote(22 + cs / 2, y + 20 + cs / 2, 30, alpha(WHITE, 0.35));
	}
	txtMax(116, y + 20, t.title, 28, TEXT, 330, 0, 1);
	txtMax(116, y + 60, t.artist, 22, MUTED, 330, 0, 0);

	const st = player ? player.state() : null;
	let label = "";
	if (playPhase === "playing") label = st && st.playing ? "正在播放" : "已暂停";
	else if (playPhase === "download") label = "缓冲中";
	else if (playPhase === "resolve") label = "加载中";
	else if (playPhase === "error") label = "无法播放";
	if (label) {
		rect(w - 36 - 116, y + 36, 116, 46, alpha(WHITE, 0.12), 23);
		txtC(w - 36 - 58, y + 59, label, 20, WHITE, 1);
	}
	if (st && st.duration > 0) {
		const r = Math.max(0, Math.min(1, st.position / st.duration));
		rect(0, height - 4, w * r, 4, RED_HI);
	}
}

function drawSources(w: number, height: number): void {
	grad(0, 0, w, 160, hex("#e8112d"), hex("#a8001c"), 1, 0);
	rect(30, 28, 132, 58, alpha(BLACK, 0.28), 29);
	txtC(96, 57, "< 返回", 26, WHITE, 1);
	txt(180, 34, "音源", 34, WHITE, 0, 2);
	txt(180, 98, "上下 选择 · 确认 操作 · 左 返回", 21, alpha(WHITE, 0.8), 0, 0);

	let y = 190;
	txt(36, y, "Shrike Music 不内置任何音源", 28, TEXT, 0, 2);
	txtMax(36, y + 46, "添加一个符合 Shrike Music Source v1 规范的 HTTP 地址（推荐歌单 / 搜索 / 热搜 / 歌曲 / 歌词）。", 22, MUTED, w - 72, 0, 0);
	txtMax(36, y + 82, "主机需在 packages/shrike/shrike.ini 放行：net = " + ID + ":<host>", 22, MUTED, w - 72, 0, 0);
	y += 150;

	const rowH = 112;
	const n = srcCount();
	if (srcCursor >= n) srcCursor = n - 1;
	if (srcCursor < 0) srcCursor = 0;
	for (let i = 0; i < n; i++) {
		const ry = y + i * rowH;
		if (ry + rowH > height - 60) break;
		const on = i === srcCursor;
		if (i < sources.length) {
			const s = sources[i];
			rect(24, ry, w - 48, rowH - 12, on ? CARD_ON : CARD, 24);
			if (on) outline(24, ry, w - 48, rowH - 12, RED, 24, 3);
			txtMax(48, ry + 16, s.name, 30, TEXT, w - 96 - 140, 0, 2);
			txtMax(48, ry + 58, s.url, 21, MUTED, w - 96 - 140, 0, 0);
			if (s.url === activeUrl) {
				rect(w - 48 - 128, ry + 28, 112, 44, RED, 22);
				txtC(w - 48 - 72, ry + 50, "使用中", 20, WHITE, 1);
			}
		} else if (i === sources.length) {
			rect(24, ry, w - 48, rowH - 12, on ? CARD_ON : alpha(WHITE, 0.04), 24);
			if (on) outline(24, ry, w - 48, rowH - 12, RED, 24, 3);
			txt(48, ry + 28, "＋ 添加音源", 28, on ? WHITE : TEXT, 0, on ? 2 : 0);
		} else {
			rect(24, ry, w - 48, rowH - 12, on ? CARD_ON : alpha(WHITE, 0.04), 24);
			if (on) outline(24, ry, w - 48, rowH - 12, RED, 24, 3);
			txt(48, ry + 28, "删除当前音源", 28, on ? ERR : alpha(ERR, 0.75), 0, on ? 2 : 0);
		}
	}
	txt(36, height - 40, "配置保存在 shrike.storage.plain（sources / active）", 20, DIM, 0, 0);
}

function drawAdd(w: number, height: number): void {
	grad(0, 0, w, 160, hex("#e8112d"), hex("#a8001c"), 1, 0);
	rect(30, 28, 132, 58, alpha(BLACK, 0.28), 29);
	txtC(96, 57, "< 返回", 26, WHITE, 1);
	txt(180, 34, "添加音源", 34, WHITE, 0, 2);
	txt(180, 98, "输入地址 · 确认 保存 · 左 取消", 21, alpha(WHITE, 0.8), 0, 0);

	const bx = 24;
	const by = 220;
	const bw = w - 48;
	const bh = 96;
	rect(bx, by, bw, bh, hex("#1e1e27"), 24);
	outline(bx, by, bw, bh, addErr ? ERR : addUrl ? RED : alpha(WHITE, 0.1), 24, 2);
	if (addUrl) {
		txtMax(bx + 30, by + 30, addUrl, 30, WHITE, bw - 60, 0, 1);
		const tw = shrike.ui.measureText(addUrl, 30, 1);
		if (tw < bw - 70) rect(bx + 34 + tw, by + 28, 3, 40, alpha(WHITE, 0.8), 1);
	} else {
		txtMax(bx + 30, by + 32, "https://example.com/music-api", 28, DIM, bw - 60, 0, 0);
	}
	if (addErr) txtMax(36, by + bh + 22, addErr, 24, ERR, w - 72, 0, 0);

	txt(36, by + bh + 96, "地址指向实现了 Shrike Music Source v1 的接口根：", 24, TEXT, 0, 2);
	txt(36, by + bh + 136, "GET /charts  ·  /charts/{id}  ·  /search?q=  ·  /hot  ·  /tracks/{id}", 22, MUTED, 0, 0);
	txt(36, by + bh + 176, "音源需对音乐内容拥有分发权利；Shrike Music 本身不提供任何内容。", 22, MUTED, 0, 0);
	txtMax(36, by + bh + 222, "主机放行：shrike.ini 里 net = " + ID + ":" + hostOf(addUrl || "example.com"), 22, DIM, w - 72, 0, 0);
}

function draw(w: number, height: number): void {
	rect(0, 0, w, height, BG);
	if (view === "home") drawHome(w, height);
	else if (view === "search") drawSearch(w, height);
	else if (view === "list") drawList(w, height);
	else if (view === "player") drawPlayer(w, height);
	else if (view === "sources") drawSources(w, height);
	else drawAdd(w, height);
	if (view !== "player" && view !== "sources" && view !== "add" && current) drawMini(w, height);
}

// ---------------------------------------------------------------------------
// Tick + app registration
// ---------------------------------------------------------------------------

/**
 * The one thing this app puts on the app bus (`music.nowPlaying`, declared in
 * shrike.ext.json): what plays now, for other apps to read with
 * `shrike.bus.get("music.nowPlaying")`. Published only when it changes; an
 * app that does not look simply never sees it.
 */
let lastNowSig = "";
function publishNowPlaying(): void {
	const st = current && player ? player.state() : null;
	const playing = !!(st && st.playing && playPhase === "playing");
	const sig = current ? keyOf(current) + "|" + playPhase + "|" + (playing ? 1 : 0) : "";
	if (sig === lastNowSig) return;
	lastNowSig = sig;
	if (!current) {
		shrike.bus.publish("music.nowPlaying", null);
		return;
	}
	shrike.bus.publish("music.nowPlaying", {
		id: current.id,
		source: current.src,
		title: current.title,
		artist: current.artist,
		playing,
		phase: playPhase,
		position: st ? Math.round(st.position) : 0,
		duration: st ? Math.round(st.duration) : current.duration,
	});
}

shrike.onTick(() => {
	// A track that played to its end: go on with the next track of the list.
	if (current && playPhase === "playing") {
		const st = player ? player.state() : null;
		if (st && !st.playing && st.duration > 1 && st.position >= st.duration - 0.3) nextTrack(1);
	}
	publishNowPlaying();
});

loadSources();
shrike.log("shrike-music loaded (TypeScript): " + (activeHost() ? "source " + activeHost() : "no source configured"));

shrike.phone.app(
	ID,
	LABEL,
	(w: number, height: number, taps: number, opened?: boolean) => {
		const keys = shrike.phone.keys();
		// Typed characters go into the search box or the add-source address.
		const typed = shrike.phone.text();
		if (typed && !opened) {
			if (view === "search") handleTyping(typed);
			else if (view === "add") handleAddTyping(typed);
		}
		if (opened) {
			shrike.log("shrike-music: open " + w + "x" + height + " view=" + view);
			clearComp();
			if (view === "search") imePrepare();
			if (active) {
				loadCharts();
				loadHot();
			}
		} else if (keys.length) {
			onKeys(keys);
		}
		// The search tab and the address form are text fields: Backspace there
		// edits the text and must not be taken as the phone's Back.
		shrike.phone.textFocus(view === "search" || view === "add");
		draw(w, height);
	},
	{ icon: "icon.png" },
);
