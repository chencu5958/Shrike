// The `shrike` global that Shrike Core exposes to every extension bundle
// running in its embedded QuickJS runtime. Extensions cannot call natives or
// touch entity handles; this is the whole API surface.
//
// Extensions live in their own folder under extensions/<id>/ with a
// `shrike.ext.json` manifest (schema shrike.ext.v1); their source is
// extensions/<id>/src/entry.ts(x), bundled to the manifest's "entry". The
// Shrike UI kit (`@shrike/ui`) is a TS library on top of `shrike.ui`.

declare const shrike: {
	/** Write a line to the VISE log. */
	log(message: string): void;
	/** Broadcast a named event on the VISE event bus (`vise.events`). */
	emit(name: string, payload?: unknown): void;
	/** Send a console command to Core (see DESIGN §5.2). */
	command(command: unknown): void;
	/** Show a bottom-right toast (`kind` defaults to "info"). */
	toast(text: string, kind?: "info" | "success" | "warning" | "error"): void;
	/** Run `fn` once per Core tick with the frame time in seconds. */
	onTick(fn: (dt: number) => void): void;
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
		/** Linear gradient rectangle; `dir`: 0 left to right, 1 top to bottom. */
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
		): void;
		/** Clip subsequent draws to this rectangle; pair with `unclip()`. */
		clip(x: number, y: number, w: number, h: number): void;
		unclip(): void;
		/** Text in overlay pixels. align: 0 left, 1 centre, 2 right. weight: 0 regular, 1 semibold, 2 bold. */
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
		 * Lay out a tree with the layout crate (Taffy) and the font metrics,
		 * in JSON: `{ w, h, n: [{ s: style, c: [child] } | { s, t, fs, fw, lh }] }`
		 * -> `{ b: [[x, y, w, h], ...], t: [null | [[line, width], ...], ...] }`.
		 * The UI kit (`@shrike/ui`) calls this for every render; the browser
		 * shim runs the same code as wasm.
		 */
		layout(json: string): string;
		/** Width in pixels of `text` at `size`, in the same face the rasterizer draws. */
		measureText(text: string, size: number, weight?: number): number;
	};

	phone: {
		/** Core: the phone tile was tapped (show the app screen for a few seconds). */
		open(): boolean;
		/** Host (VISE): the game phone is open (`vise.gameui.phone.is_open`). */
		isOpen(): boolean;
		/** Host (VISE): normalized (0..1) phone screen rect `[x, y, w, h]`. */
		screenRect(): number[];
		/** The phone screen rect in overlay pixels `[x, y, w, h]` (rect x viewport). */
		screenPixels(): number[];
		/** The phone display's size in pixels: [690, 1206]. */
		size(): number[];
		/**
		 * Register an app on the phone: a tile `label` on the phone home grid plus
		 * `draw(w, h, taps)`, called every tick with the display size and the tile
		 * launches since the last tick. Inside `draw` the ordinary `shrike.ui.*`
		 * calls go to the phone display (the player's 3D phone glass) instead of
		 * the overlay; returning without drawing closes the screen. The id
		 * "shrike_core" attaches to Core's own tile ("Shrike Core (TS)").
		 */
		app(
			id: string,
			label: string,
			draw: (w: number, h: number, taps: number, opened?: boolean) => void,
		): void;
		/** Close the active app's screen: back to the phone home. */
		close(): void;
	};
};

// TSX extensions use `h` as the JSX factory (`sdk/ui.ts`); elements take any
// props, so `<div style={...}>` type-checks without a JSX library.
declare namespace JSX {
	interface IntrinsicElements {
		[elem: string]: any;
	}
}
