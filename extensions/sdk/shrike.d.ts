// The `shrike` global that Shrike Core exposes to every extension bundle
// running in its embedded QuickJS runtime. Extensions cannot call natives or
// touch entity handles; this is the whole API surface. Nothing here knows
// which host (game / loader) it runs in: the host adapter is the only layer
// that does, so an extension stays portable between hosts.
//
// Extensions live in their own folder under extensions/src/<id>/ with a
// `shrike.ext.json` manifest (schema shrike.ext.v1); their source is
// extensions/src/<id>/src/entry.ts(x), bundled to extensions/dist/<id>/<entry>
// (the manifest's "entry"; `pnpm dist` packs it into packages/shrike). The
// Kestrel UI Engine UI kit (`@shrike/ui`, the codename of Shrike Core's UI
// engine) is a TS library on top of `shrike.ui`: `render` / `h` / `Fragment`,
// the text helpers and the components (`createStore`, `focusList`, `Chip`,
// `Card`, `StatusBar`, `TabBar`, `ActionButton`, `Sheet`, `ScrollBox`).
// Animations are part of the runtime itself: `shrike.anim` (Core's anim.rs).

declare const shrike: {
	/** Write a line to the host log. */
	log(message: string): void;
	/**
	 * Events for the host: `emit(name, payload)` hands a named event and its
	 * JSON payload to the host. The host decides what to do with it; nothing
	 * in an extension or in Core knows which host it is.
	 */
	host: {
		emit(name: string, payload?: unknown): void;
		/**
		 * Open `url` (http or https only) in the player's default browser.
		 * False for any other scheme or when the host cannot open a browser.
		 * Core logs `host.openUrl: <url> (opened|failed)`.
		 */
		openUrl(url: string): boolean;
	};
	/** Show a bottom-right toast (`kind` defaults to "info"). */
	toast(text: string, kind?: "info" | "success" | "warning" | "error"): void;
	/**
	 * Animations, provided by Core (`crates/shrike-core/src/anim.rs`): the
	 * curves, timing, delay / loop / alternate, keyed transitions, stagger and
	 * sequences are evaluated in Rust; a frame only reads a number. Names are
	 * anime.js': "linear", "inQuad" ... "outCubic", "inOutSine", "outBack",
	 * "outElastic", "outBounce" (default "outCubic").
	 *
	 *   const t = shrike.anim.to("panel.x", 120, { from: 0, duration: 240 });
	 *   shrike.onTick((dt) => { t.tick(dt * 1000); draw(t.value); });
	 */
	anim: {
		/** A tween of one number, passive: it moves only when `tick` is called. */
		animate(from: number, to: number, options?: AnimOptions): AnimTween;
		/**
		 * Immediate-mode transition: one tween per `key`. The first call starts
		 * at `options.from` (0) and heads for `to`; when `to` changes the same
		 * tween starts again from wherever it is (a focus ring halfway out eases
		 * back from the middle).
		 */
		to(key: string, to: number, options?: AnimToOptions): AnimTween;
		/** Forget one transition, or every one when `key` is omitted. */
		forget(key?: string): void;
		/** `count` tweens staggered by `options.each` ms (default 60). */
		stagger(from: number, to: number, count: number, options?: AnimStaggerOptions): AnimTween[];
		/** Run tweens one after another; `tick` advances only the current one. */
		sequence(tweens: AnimTween[]): AnimTimeline;
		/** Evaluate a named curve at linear progress `t` (0..1). */
		ease(name: string, t: number): number;
	};
	/**
	 * Persistent storage, one namespace per extension, kept by Core
	 * (`crates/shrike-core/src/storage.rs`).
	 *
	 * - `plain`: a readable JSON file (`%APPDATA%/Shrike/extensions/<id>/plain.json`
	 *   on Windows): settings, UI state, cache indexes. The player can read,
	 *   back up and edit it.
	 * - `secure`: the same data sealed with Windows DPAPI (current user):
	 *   tokens and other credentials. It does not decrypt on another machine
	 *   or under another user. Needs `"storage": { "secure": true }` in the
	 *   extension's `shrike.ext.json`; without it every call throws.
	 *
	 * Values are JSON: `set(key, value)` takes anything JSON can hold and
	 * `get(key)` returns it (`null` when unset). Keys are 1..128 bytes. Quotas
	 * per extension: plain 256 KiB, secure 64 KiB; a write over the quota or
	 * with a bad key throws. A file that cannot be read (sealed for another
	 * user or machine, or not a JSON object) makes `get` / `set` / `keys`
	 * throw and is left untouched: only `clear()` resets it.
	 */
	storage: {
		plain: StorageArea;
		secure: StorageArea;
	};
	/** Run `fn` once per Core tick with the frame time in seconds. */
	onTick(fn: (dt: number) => void): void;
	/**
	 * True while the game's pause menu (ESC) is open and this extension is
	 * paused with it. By default the menu pauses everything — no ticks, no
	 * phone draw (the glass keeps its last frame), the phone audio / video
	 * it opened pause — unless its `shrike.ext.json` declares the matching
	 * `"background"` capability ("audio", "video", "tick", "net").
	 */
	paused(): boolean;
	/** Run `fn` when the pause menu closes and the extension runs again. */
	onResume(fn: () => void): void;
	/**
	 * The game the host is running: read-only facts about the running game,
	 * for apps that adapt to it (auto-detection).
	 */
	game: {
		/**
		 * The game's current display language as a tag: "en", "fr", "de",
		 * "it", "es", "pt-BR", "pl", "ru", "ko", "zh-TW", "ja", "es-MX",
		 * "zh-CN". "en" when the host cannot tell. Read fresh on every call
		 * (the language lives in the game's own settings, not in Shrike or
		 * the host), so an app can pick its strings at load time or follow a
		 * switch. `shrike.language` on the bus carries the same value for
		 * extensions and the outside world.
		 */
		language(): string;
		/**
		 * The game's world clock, refreshed once per tick: `{ hour, minute,
		 * second, day, month, year, weekday }`. Month is 1-based; weekday is
		 * 0 = Sunday through 6 = Saturday. `null` when the host cannot tell
		 * (Core keeps its last answer, so a `null` here means "no clock yet",
		 * not "the clock went away").
		 */
		clock(): {
			hour: number;
			minute: number;
			second: number;
			day: number;
			month: number;
			year: number;
			weekday: number;
		} | null;
	};
	/** Monotonic clock in microseconds (for measuring work inside an extension). */
	now(): number;
	/**
	 * Wrap `fn` so every call is timed as a span called `name`. The span
	 * shows up under this extension in the DebugUI flame view (F3).
	 */
	profile<T extends (...args: any[]) => any>(name: string, fn: T): T;
	/** Open a timed span by hand; pair with `spanEnd()`. */
	spanBegin(name: string): void;
	spanEnd(): void;

	/**
	 * The app data bus: opt-in only. `publish` keeps the latest value of a key
	 * for other apps to `get`; `emit` sends a one-shot event to the apps that
	 * subscribed with `on`. An app that never publishes a key simply is not
	 * on the bus (readers get `null`). Only the keys the manifest lists under
	 * `"bus"` work: `publish` keys must sit under the app's own namespace
	 * (`{"namespace": "music", "publish": ["music.nowPlaying"]}`),
	 * `subscribe` patterns are exact keys or `prefix.*`.
	 */
	bus: {
		/** Store `value` as the latest value of `key`. False when refused. */
		publish(key: string, value: unknown): boolean;
		/** Send a one-shot event `key` to the subscribers (not to yourself). */
		emit(key: string, value: unknown): boolean;
		/** `{ value, from, at }` of the latest `publish`, or null. */
		get(key: string): { value: unknown; from: string; at: number } | null;
		/**
		 * Subscribe to events on `pattern` (exact key or `prefix.*`). `fn` runs
		 * at the start of this extension's tick: `fn(key, value, from)`. Returns
		 * the unsubscribe function.
		 */
		on(pattern: string, fn: (key: string, value: unknown, from: string) => void): () => void;
	};

	debug: {
		/**
		 * Publish a number for the DebugUI "Custom" page, under `section`.
		 * Values persist until replaced; call again to update.
		 */
		metric(section: string, name: string, value: number, unit?: string): void;
		/** Append a text row to the DebugUI "Custom" page (8 kept per section). */
		note(section: string, text: string): void;
	};

	ui: {
		/** Filled rectangle in overlay pixels, origin top-left. */
		rect(
			x: number,
			y: number,
			w: number,
			h: number,
			r: number,
			g: number,
			b: number,
			a: number,
			rounding?: number,
		): void;
		/** Rounded rectangle border, `thickness` pixels wide. */
		rectOutline(
			x: number,
			y: number,
			w: number,
			h: number,
			r: number,
			g: number,
			b: number,
			a: number,
			rounding?: number,
			thickness?: number,
		): void;
		/** Line segment. */
		line(
			x1: number,
			y1: number,
			x2: number,
			y2: number,
			r: number,
			g: number,
			b: number,
			a: number,
			thickness?: number,
		): void;
		/** Linear gradient rectangle; `dir`: 0 left to right, 1 top to bottom; `rounding` rounds the corners (0 = square). */
		gradient(
			x: number,
			y: number,
			w: number,
			h: number,
			r0: number,
			g0: number,
			b0: number,
			a0: number,
			r1: number,
			g1: number,
			b1: number,
			a1: number,
			dir?: number,
			rounding?: number,
		): void;
		/** Clip subsequent draws to this rectangle; pair with `unclip()`. */
		clip(x: number, y: number, w: number, h: number): void;
		unclip(): void;
		/**
		 * Text in overlay pixels. align: 0 left, 1 centre, 2 right. weight: 0
		 * regular, 1 semibold, 2 bold. `y` is the top of capital letters (the
		 * rasterizer anchors the glyphs there); for a CSS-like line box use
		 * `textTop` / `textCenterY` from `@shrike/ui`.
		 */
		text(
			x: number,
			y: number,
			text: string,
			sizePx: number,
			r: number,
			g: number,
			b: number,
			a: number,
			align?: number,
			weight?: number,
		): void;
		/** Like `text`, but cut to `maxWidth` pixels with a trailing ellipsis. */
		textMax(
			x: number,
			y: number,
			text: string,
			sizePx: number,
			r: number,
			g: number,
			b: number,
			a: number,
			align?: number,
			weight?: number,
			maxWidth?: number,
		): void;
		/** Overlay viewport size in pixels: [width, height]. */
		viewport(): number[];
		/**
		 * Draw a frame of a video opened with `shrike.phone.video(id, file)`:
		 * the frame for the current time is expanded and uploaded only when it
		 * changes. `alpha` (0..1) fades the frame.
		 */
		videoFrame(id: string, x: number, y: number, w: number, h: number, alpha?: number): void;
		/**
		 * Draw a picture file (png / jpg / gif / bmp, decoded by the host's
		 * image decoder): `path` is an absolute path (such as the `path` of an
		 * `http.fetch` with `save`), a name in this extension's `assets/`, or a
		 * name under the package's `textures/media/`. The file is decoded once
		 * per change into the display's image list under `id` (longest side
		 * `maxSide`, 512 by default), then drawn like a video frame.
		 * Returns false (and draws nothing) when the file is not found or
		 * cannot be decoded.
		 */
		picture(
			id: string,
			path: string,
			x: number,
			y: number,
			w: number,
			h: number,
			alpha?: number,
			maxSide?: number,
		): boolean;
		/**
		 * Lay out a tree with the layout crate (Taffy) and the font metrics,
		 * in JSON: `{ w, h, n: [{ s: style, c: [child] } | { s, t, fs, fw, lh }] }`
		 * -> `{ b: [[x, y, w, h], ...], t: [null | [[line, width], ...], ...] }`.
		 * The UI kit (`@shrike/ui`) calls this for every render; the browser
		 * shim runs the same code as wasm.
		 */
		layout(json: string): string;
		/** Retained node tree: apply one patch batch, returns created ids. */
		patch(nums: number[], texts?: string[]): number[];
		/** The kit's layout path: a flat number list in and out (see sdk/ui.ts). */
		layoutFlat(nums: number[], texts: string[]): { ok: boolean; n?: number[]; t?: string[]; error?: string };
		/** Width in pixels of `text` at `size`, in the same face the rasterizer draws. */
		measureText(text: string, size: number, weight?: number): number;
		/**
		 * A whole frame of draw ops in one call: `nums` is a flat list of
		 * numbers, each op starting with its code (0 rect `x y w h r g b a
		 * rounding`, 1 outline `x y w h r g b a rounding thickness`, 2 line
		 * `x1 y1 x2 y2 r g b a thickness`, 3 gradient `x y w h r0 g0 b0 a0 r1
		 * g1 b1 a1 dir rounding`, 4 clip `x y w h`, 5 unclip, 6 text `x y size
		 * r g b a align weight`, 7 textMax `x y size r g b a align weight
		 * maxWidth`, 8 picture `x y w h alpha maxSide textIndex textIndex+1`
		 * (a picture file decoded into the frame's image list under the id
		 * text 0, from the path text 1), 9 textSpaced `x y size r g b a align
		 * weight maxWidth letterSpacing`), `texts` the strings for the text
		 * ops in order. Same result as the individual calls with one FFI call
		 * and one lock; the UI kit draws a frame through it.
		 */
		batch(nums: number[], texts: string[]): void;
	};

	phone: {
		/**
		 * Core: the phone's app tile was tapped recently (the host reports the
		 * launches; this is the same launch, held for a few seconds).
		 */
		tileTapped(): boolean;
		/** The host's phone is open (its home is up). */
		isOpen(): boolean;
		/** The phone screen rect, normalized (0..1): `[x, y, w, h]`. */
		screenRect(): number[];
		/** The phone screen rect in overlay pixels `[x, y, w, h]` (rect x viewport). */
		screenPixels(): number[];
		/** The phone display's size in pixels: [690, 1206]. */
		size(): number[];
		/**
		 * Navigation keys pressed since the last tick while an app screen is up:
		 * "up", "down", "left", "right", "accept", "back". The host switches the
		 * game's own phone navigation off while the screen is on the glass and
		 * the app takes the keys (the default; see `app` options.keys), so these
		 * keys belong to the app (the phone home stays still).
		 */
		keys(): string[];
		/**
		 * Characters typed on the keyboard since the last call, for a text
		 * field: printable ASCII (letters, digits, punctuation, space; Shift
		 * gives capitals and symbols) and "\b" for Backspace. Enter and the
		 * arrows are not text: they arrive through `keys()`.
		 *
		 * The host delivers key codes only (no system IME text), so Chinese is
		 * typed inside the app: see the pinyin IME (src/ime.ts) in the
		 * shrike-music extension, which turns a-z into words and characters.
		 *
		 * A lone Shift tap (pressed and released with no other key in between)
		 * is reported as "\u{1}": Shift+letter still types the capital, and the
		 * app uses the tap to switch between Chinese and English input.
		 */
		text(): string;
		/**
		 * The app has a text field focused: Backspace edits it and the phone's Back
		 * event (which normally closes the app screen) is held off. Call it every
		 * draw (it is a level, not an edge): `shrike.phone.textFocus(view === "search")`.
		 */
		textFocus(on: boolean): void;
		/**
		 * Register an app on the phone: a tile `label` on the phone home grid plus
		 * `draw(w, h, taps)`, called every tick with the display size and the tile
		 * launches since the last tick. Inside `draw` the ordinary `shrike.ui.*`
		 * calls go to the phone display (the player's 3D phone glass) instead of
		 * the overlay; returning without drawing closes the screen. The id
		 * "shrike_core" attaches to Core's own tile ("Shrike Core (TS)").
		 *
		 * `options.keys` says what the screen does with the phone's keyboard
		 * (Core owns the policy; the game's own phone controls are switched off
		 * while an app takes the keys):
		 *  - omitted / true / "app": the app takes the phone's navigation keys,
		 *    arrows + Enter by default;
		 *  - false / "game": the phone's own navigation is left alone and
		 *    `shrike.phone.keys()` stays empty;
		 *  - object: replace individual bindings, e.g.
		 *    `{ up: "w", down: "s", left: "a", right: "d" }` (a VK code, a key
		 *    name such as "w", "arrowup", "enter", "space", "esc", "f1", or
		 *    false to unbind; "back" is unbound by default).
		 *
		 * `options.icon` is the tile's icon: a picture file (PNG/JPEG/...) in
		 * this extension's `assets/` folder, e.g. `{ icon: "icon.png" }`. It is
		 * decoded once (at most 128 px on its longer side) and shown on the
		 * phone home grid; omitted, the host draws its own generated icon.
		 */
		app(
			id: string,
			label: string,
			draw: (w: number, h: number, taps: number, opened?: boolean) => void,
			options?: {
				icon?: string;
				keys?:
					| false
					| true
					| "app"
					| "game"
					| {
							up?: number | string | false;
							down?: number | string | false;
							left?: number | string | false;
							right?: number | string | false;
							accept?: number | string | false;
							back?: number | string | false;
					  };
			},
		): void;
		/** Close the active app's screen: back to the phone home. */
		close(): void;
		/**
		 * Open a video from this extension's `assets/` folder: `.mp4` (full
		 * colour, with its audio) or `.bin` (1-bit `BAF1` dot-art frames).
		 * Playback starts at once and loops. Returns a handle, or null when the
		 * file cannot be opened. Draw it with `shrike.ui.videoFrame(id, ...)`.
		 */
		video(id: string, file: string): VideoHandle | null;
		/**
		 * Play a song (mp3 / wav / mp4) from this extension's `assets/` folder
		 * through the host's default output device. Returns a handle, or null
		 * when the file cannot be opened.
		 */
		audio(id: string, file: string): AudioHandle | null;
	};

	/**
	 * SRK modules: native capabilities the host adapter registered with Core
	 * (a game engine, a device, ...). `shrike.srk.<id>.<fn>` is the only place
	 * a module's API can live, and the object holds exactly the functions the
	 * module declared — nothing else of a module is reachable. Core checks
	 * every call against the permissions the module declared.
	 *
	 * A host that registered no modules has an empty object: guard for
	 * `shrike.srk.<id>` being undefined. An id with a dash is reached with
	 * brackets: `shrike.srk["shrike-911"].state()`.
	 */
	srk: {
		[id: string]: { [fn: string]: (...args: any[]) => any };
	};

	/**
	 * HTTP: `fetch` starts a request and returns a Promise that settles on a
	 * later tick (requests run on the host's own thread — system proxy, TLS,
	 * redirects — so a slow server never stalls the game). While the game's
	 * pause menu is open the extension's ticks do not run, so a pending
	 * request settles after it closes.
	 */
	http: {
		/**
		 * `url` must be http(s). `method` defaults to POST when a `body` is
		 * given, GET otherwise. `headers` is a plain object. `save: "name"`
		 * streams the body to `<package>/textures/media/cache/<name>` and the
		 * response's `path` says where it went; otherwise the body is kept in
		 * memory for `text()` / `json()`. `timeoutMs` defaults to 20000.
		 * `onProgress(bytes)` is called every tick while the body arrives.
		 *
		 * Resolves with an {@link HttpResponse} for any HTTP status (check
		 * `ok`); rejects with an `Error` (its `status` is the HTTP status, 0
		 * when there was none) when the request could not be made or timed out.
		 *
		 * The extension's `shrike.ext.json` must name the hosts it may reach:
		 * `"net": { "allow": ["api.example.com", "*.example.com"] }` (`*.` is a
		 * subdomain wildcard; the apex itself needs its own entry). Without it
		 * every request is refused, unless the package owner granted the host
		 * for this extension in the package's `shrike.ini`
		 * (`net = ext:api.example.com, ext:*.example.com`, one `ext:host` item
		 * per host) — that is how a player whose sources the user configures
		 * reaches them without shipping any host in its manifest. Core
		 * enforces, per extension: request
		 * bodies up to 1 MiB, 20 requests per second (burst 40), at most 8 in
		 * flight, response bodies up to 16 MiB in memory / 256 MiB saved to
		 * disk. Refusals and every request are logged with the extension id
		 * (a request made from a promise callback still belongs to the
		 * extension whose callback queued it).
		 */
		fetch(
			url: string,
			options?: {
				method?: string;
				headers?: Record<string, string>;
				body?: string;
				save?: string;
				timeoutMs?: number;
				onProgress?: (bytes: number) => void;
			},
		): Promise<HttpResponse>;
	};
};

/** One namespace of `shrike.storage` (`plain` or `secure`). */
interface StorageArea {
	/** The value of `key`, or `null` when it is not set. */
	get(key: string): unknown;
	/**
	 * Store `value` (anything JSON can hold). Throws when the key is invalid
	 * or the namespace is over its quota.
	 */
	set(key: string, value: unknown): boolean;
	/** Remove `key`; true when it was there. */
	remove(key: string): boolean;
	/** Every key, sorted. */
	keys(): string[];
	/** Drop the whole namespace (its file is removed). */
	clear(): void;
}

/** Options shared by every tween of `shrike.anim`. Times are milliseconds. */
interface AnimOptions {
	/** Length of one pass (default 300). */
	duration?: number;
	/** Time before the first pass starts (default 0). */
	delay?: number;
	/** A named curve (default "outCubic"); see `shrike.anim.ease`. */
	ease?: string;
	/** Extra passes after the first; `true` repeats forever (default false). */
	loop?: boolean | number;
	/** Every other pass runs backwards (default false). */
	alternate?: boolean;
	/** Called on every tick that moves the value: `(value, linear t)`. */
	onUpdate?: (value: number, t: number) => void;
	/** Called once when the last pass ends (not after `cancel`). */
	onComplete?: () => void;
}

/** `shrike.anim.to` options: the tween options plus the value to start from. */
interface AnimToOptions extends AnimOptions {
	/** Value a new tween starts from (default 0). */
	from?: number;
}

/** `shrike.anim.stagger` options: the tween options plus the step between items. */
interface AnimStaggerOptions extends AnimOptions {
	/** Delay between neighbours in ms (default 60). */
	each?: number;
}

/** A running animation of one number (see `shrike.anim.animate`). */
interface AnimTween {
	/** Current (eased) value. */
	readonly value: number;
	/** Linear progress of the current pass, 0..1. */
	readonly t: number;
	/** True once the animation has ended (or was cancelled). */
	readonly done: boolean;
	/** While true `tick` does not move the value. */
	paused: boolean;
	/**
	 * Advance by `dtMs` milliseconds; without an argument the time since the
	 * last tick is used (the host clock, `shrike.now()`). Returns `value`.
	 */
	tick(dtMs?: number): number;
	/** Jump to linear progress `t` of the current pass. */
	seek(t: number): AnimTween;
	/** Start again from the beginning (delay included). */
	restart(): AnimTween;
	/** Stop for good: no more ticks, no `onComplete`. */
	cancel(): void;
}

/** A sequence of tweens (`shrike.anim.sequence`). */
interface AnimTimeline {
	readonly done: boolean;
	/** Advance by `dtMs` (or the host clock) and the current tween with it. */
	tick(dtMs?: number): void;
	/** Stop every tween of the sequence. */
	cancel(): void;
}

/** A video opened with `shrike.phone.video(id, file)`. */
interface VideoHandle {
	readonly id: string;
	readonly width: number;
	readonly height: number;
	readonly count: number;
	readonly fps: number;
	/** Length in seconds. */
	readonly duration: number;
	/** The current frame and clock, or null when the video is no longer open. */
	state(): {
		frame: number;
		count: number;
		fps: number;
		playing: boolean;
		time: number;
		duration: number;
	} | null;
	play(): void;
	pause(): void;
	toggle(): void;
	/** Jump to `frame` (fractional). */
	seek(frame: number): void;
	/** Drop the video (its frames can no longer be drawn). */
	close(): void;
}

/** Audio opened with `shrike.phone.audio(id, file)`. */
interface AudioHandle {
	readonly id: string;
	/** Length in seconds. */
	readonly duration: number;
	/** The audio's clock (seconds), or null when it is no longer the open file. */
	state(): { playing: boolean; position: number; duration: number } | null;
	/**
	 * `count` log-spaced spectrum bands (0..1, 40 Hz..12 kHz) of the open
	 * audio file, for a visualizer. Empty when `id` is not the open file.
	 */
	bands(count?: number): number[];
	play(): void;
	pause(): void;
	toggle(): void;
	/** Jump to `seconds`. */
	seek(seconds: number): void;
	/** Rewind to the start (the file stays open). */
	stop(): void;
	/** Free the file. */
	close(): void;
}

/** The answer to `shrike.http.fetch`. */
interface HttpResponse {
	ok: boolean;
	status: number;
	/** Body length in bytes. */
	size: number;
	/** Content-Type header. */
	type: string;
	/** Absolute path of the saved file (`save`), else null. */
	path: string | null;
	/** The body as UTF-8 text (empty for a saved file). */
	text(): string;
	/** The body parsed as JSON. */
	json<T = unknown>(): T;
}

// TSX extensions use `h` as the JSX factory (`sdk/ui.ts`); elements take any
// props, so `<div style={...}>` type-checks without a JSX library. The same
// module (`@shrike/ui`) exports `render`, the text helpers `textTop` /
// `textCenterY`. Animations are the runtime's `shrike.anim` (see above).
declare namespace JSX {
	interface IntrinsicElements {
		[elem: string]: any;
	}
}
