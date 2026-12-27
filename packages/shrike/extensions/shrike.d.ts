// The `shrike` global that Shrike Core exposes to every extension bundle
// running in its embedded QuickJS runtime. Extensions cannot call natives or
// touch entity handles; this is the whole API surface.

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
		/** Overlay viewport size in pixels: [width, height]. */
		viewport(): number[];
	};

	phone: {
		/** True while the phone app screen is open (set by a phone tile tap). */
		open(): boolean;
	};
};
