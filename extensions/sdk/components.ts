// Kestrel UI Engine - components and a tiny store on top of the immediate-mode
// kit (`ui.ts`).
//
// Components are plain functions that return a VNode: no framework, no VDOM.
// They are built for a D-pad: focus is an index into a list of ids
// (`focusList`), not an `onClick`. Animations are the runtime's native
// `shrike.anim` (Core's anim.rs), and `keepVisible` / `ScrollBox` scroll the
// focused item into view.

import { h, onFrame, type Child, type Dim, type Style, type VNode } from "./ui.ts";

// ---------------------------------------------------------------------------
// Store: the state an app redraws from. `version` changes on every write, so
// a frame can skip the whole render when nothing moved:
//
//   const s = createStore({ tab: "resp" });
//   let seen = -1;
//   shrike.onTick((dt) => {
//     if (s.version === seen) return;
//     seen = s.version;
//     render(<App s={s} />, 0, 0, 690, 1206);
//   });
// ---------------------------------------------------------------------------

export interface Store<T> {
	/** Increases on every write (the "dirty" flag of a redraw loop). */
	readonly version: number;
	get(): T;
	/** Replace the value, or `next(prev)`; notifies subscribers. */
	set(next: T | ((prev: T) => T)): void;
	/** Mutate in place, then count it as a change. */
	update(fn: (value: T) => void): void;
	/** Run `fn` after every change; returns the unsubscribe function. */
	subscribe(fn: (value: T) => void): () => void;
}

export function createStore<T extends object>(initial: T): Store<T> {
	let value = initial;
	let version = 0;
	const subs = new Set<(value: T) => void>();
	const changed = () => {
		version++;
		for (const fn of subs) fn(value);
	};
	return {
		get version() {
			return version;
		},
		get: () => value,
		set(next) {
			value = typeof next === "function" ? (next as (prev: T) => T)(value) : next;
			changed();
		},
		update(fn) {
			fn(value);
			changed();
		},
		subscribe(fn) {
			subs.add(fn);
			return () => subs.delete(fn);
		},
	};
}

// ---------------------------------------------------------------------------
// Focus: an index into a list of ids (the D-pad model: up/down move it).
// ---------------------------------------------------------------------------

export interface FocusList {
	readonly count: number;
	ids(): string[];
	/** The focused id (`""` when the list is empty). */
	id(): string;
	index(): number;
	/** Move the focus by `delta`, wrapping around; returns the new id. */
	move(delta: number): string;
	/** Focus `id` when it is in the list. */
	select(id: string): void;
	/** Focus the id at `index` (clamped). */
	set(index: number): void;
}

export function focusList(ids: string[], initial = 0): FocusList {
	let i = Math.min(Math.max(0, initial), Math.max(0, ids.length - 1));
	return {
		get count() {
			return ids.length;
		},
		ids: () => ids,
		index: () => i,
		id: () => ids[i] ?? "",
		move(delta) {
			if (!ids.length) return "";
			i = (((i + delta) % ids.length) + ids.length) % ids.length;
			return ids[i];
		},
		select(id) {
			const k = ids.indexOf(id);
			if (k >= 0) i = k;
		},
		set(k) {
			i = Math.min(Math.max(0, k), Math.max(0, ids.length - 1));
		},
	};
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

/** Mix two RGB triples: `k` 0 = `a`, 1 = `b`. */
export function mixColor(a: number[], b: number[], k: number): string {
	const m = (i: number) => Math.round(a[i] + (b[i] - a[i]) * k);
	return "rgb(" + m(0) + "," + m(1) + "," + m(2) + ")";
}

/** Small rounded label (a status chip, a count, a tag). */
export function Chip(props: {
	text: string;
	color?: string;
	bg?: string;
	border?: string;
	fontSize?: number;
	paddingX?: number;
	paddingY?: number;
}): any {
	return h(
		"div",
		{
			style: {
				paddingX: props.paddingX ?? 10,
				paddingY: props.paddingY ?? 4,
				borderRadius: 999,
				backgroundColor: props.bg ?? "rgba(255,255,255,0.09)",
				borderWidth: props.border ? 1 : 0,
				borderColor: props.border ?? "rgba(0,0,0,0)",
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
			},
		},
		h("div", { style: { fontSize: props.fontSize ?? 17, fontWeight: 600, color: props.color ?? "#c6d2e4" } }, props.text),
	);
}

/** Rounded surface box; `focused` draws the blue focus ring, fading in with `glow` (0..1). */
export function Card(props: {
	children?: Child;
	padding?: number | Dim;
	radius?: number;
	background?: string;
	borderColor?: string;
	borderWidth?: number;
	focused?: boolean;
	glow?: number;
	style?: Style;
}): any {
	const g = props.focused ? (props.glow ?? 1) : 0;
	const style: Style = {
		borderRadius: props.radius ?? 30,
		backgroundColor: props.background ?? "rgba(255,255,255,0.055)",
		borderWidth: props.focused ? Math.max(2, props.borderWidth ?? 0) : (props.borderWidth ?? 1),
		borderColor: props.focused
			? "rgba(77,163,255," + g.toFixed(3) + ")"
			: (props.borderColor ?? "rgba(255,255,255,0.085)"),
		padding: props.padding ?? 20,
		display: "flex",
		flexDirection: "column",
		...props.style,
	};
	return h("div", { style }, props.children);
}

/** Status bar: clock on the left, `right` (5G, battery) on the right. */
export function StatusBar(props: { time?: string; right?: string; height?: number }): any {
	return h(
		"div",
		{
			style: {
				height: props.height ?? 52,
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				justifyContent: "space-between",
				paddingX: 28,
			},
		},
		h("div", { style: { fontSize: 20, fontWeight: 700, color: "#eaf1fb" } }, props.time ?? ""),
		h("div", { style: { fontSize: 18, fontWeight: 700, color: "#8794ab" } }, props.right ?? ""),
	);
}

/**
 * Bottom tab bar with a highlight pill that slides between the tabs (260 ms);
 * labels light up as the pill passes under them. Give each bar its own `key`
 * when a screen has more than one.
 */
export function TabBar(props: {
	tabs: { id: string; label: string }[];
	active: string;
	width: number;
	height?: number;
	pillWidth?: number;
	key?: string;
}): any {
	const barH = props.height ?? 96;
	const list = props.tabs;
	const index = Math.max(0, list.findIndex((t) => t.id === props.active));
	const padX = 24;
	const tabW = (props.width - padX * 2) / Math.max(1, list.length);
	const pillW = props.pillWidth ?? 116;
	const pillH = 48;
	const target = padX + index * tabW + (tabW - pillW) / 2;
	// `from: target` on creation: a bar that is drawn for the first time shows
	// its pill under the active tab at once; later tab changes slide from
	// wherever the pill is.
	const slide = shrike.anim.to((props.key ?? "tabbar") + ".x", target, {
		duration: 260,
		ease: "outCubic",
		from: target,
	});
	slide.tick();
	const center = slide.value + pillW / 2;
	const dim = [0x5c, 0x68, 0x80];
	const lit = [0x8c, 0xc4, 0xff];
	// How lit tab `i` is while the pill's centre is at `c`.
	const lightOf = (i: number, c: number) => {
		const d = Math.abs(padX + i * tabW + tabW / 2 - c);
		return Math.max(0, Math.min(1, 1 - d / tabW));
	};
	// The pill's `translateX` and the dots' `opacity` are draw-time fields, so
	// a cached tree (render with a key) keeps sliding through this hook; the
	// label colours are baked in when the tree is built (a tab change rebuilds
	// it, so the new tab is lit at once).
	const pill: Style = {
		position: "absolute",
		left: 0,
		top: 10,
		width: pillW,
		height: pillH,
		borderRadius: 999,
		backgroundColor: "rgba(77,163,255,0.16)",
		translateX: slide.value,
	};
	const dots: Style[] = [];
	onFrame(() => {
		slide.tick();
		pill.translateX = slide.value;
		const c = slide.value + pillW / 2;
		for (let i = 0; i < dots.length; i++) dots[i].opacity = lightOf(i, c);
	});
	return h(
		"div",
		{ style: { height: barH, display: "flex", flexDirection: "column" } },
		h("div", { style: { height: 1, backgroundColor: "rgba(255,255,255,0.085)" } }),
		h(
			"div",
			{ style: { height: barH - 1, position: "relative" } },
			h("div", { style: pill }),
			h(
				"div",
				{
					style: {
						height: "100%",
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
						paddingX: padX,
						paddingBottom: 8,
					},
				},
				...list.map((t, i) => {
					const dot: Style = {
						width: 12,
						height: 12,
						borderRadius: 999,
						backgroundColor: "rgba(77,163,255,1)",
						opacity: lightOf(i, center),
					};
					dots.push(dot);
					return h(
						"div",
						{
							style: {
								flexGrow: 1,
								display: "flex",
								flexDirection: "column",
								alignItems: "center",
								justifyContent: "center",
								gap: 6,
							},
						},
						h(
							"div",
							{
								style: {
									width: pillW,
									height: pillH,
									display: "flex",
									flexDirection: "row",
									alignItems: "center",
									justifyContent: "center",
								},
							},
							h("div", { style: { fontSize: 22, fontWeight: 700, color: mixColor(dim, lit, i === index ? 1 : 0) } }, t.label),
						),
						h("div", { style: dot }),
					);
				}),
			),
		),
	);
}

/** Wide tinted button for the confirm action (red); the focus ring fades in with `glow`. */
export function ActionButton(props: { text: string; focused: boolean; glow?: number; height?: number }): any {
	const g = props.focused ? (props.glow ?? 1) : 0;
	return h(
		"div",
		{
			style: {
				height: props.height ?? 84,
				borderRadius: 22,
				backgroundColor: "rgba(255,84,104," + (0.04 + 0.08 * g).toFixed(3) + ")",
				borderWidth: props.focused ? 2 : 1,
				borderColor: props.focused
					? "rgba(255,84,104," + (0.28 + 0.72 * g).toFixed(3) + ")"
					: "rgba(255,84,104,0.28)",
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				justifyContent: "center",
			},
		},
		h("div", { style: { fontSize: 24, fontWeight: 700, color: "#ff9aa6" } }, props.text),
	);
}

/**
 * Bottom sheet: a dimmed backdrop and a panel that slides up and fades in.
 * `open` is 0..1 (tick `shrike.anim.to(key + ".open", 1, { from: 0 })` while it is
 * showing). The panel is clipped by the screen box, so it slides in from below.
 */
export function Sheet(props: {
	width: number;
	height: number;
	open: number;
	panelHeight?: number;
	radius?: number;
	background?: string;
	children?: Child;
}): any {
	const panelH = props.panelHeight ?? 620;
	return h(
		"div",
		{
			style: {
				position: "absolute",
				left: 0,
				top: 0,
				width: props.width,
				height: props.height,
				backgroundColor: "rgba(3,6,12," + (0.68 * props.open).toFixed(3) + ")",
				overflow: "hidden",
				display: "flex",
				flexDirection: "column",
				justifyContent: "flex-end",
			},
		},
		h(
			"div",
			{
				style: {
					height: panelH,
					opacity: props.open,
					translateY: Math.round((1 - props.open) * 260),
					backgroundColor: props.background ?? "#0e1523",
					borderWidth: 1,
					borderColor: "rgba(255,255,255,0.085)",
					borderRadius: props.radius ?? 44,
					paddingX: 34,
					paddingTop: 20,
					paddingBottom: 34,
					display: "flex",
					flexDirection: "column",
					alignItems: "center",
				},
			},
			props.children,
		),
	);
}

/**
 * A clipped box whose content is shifted by `scrollY` at draw time (layout is
 * untouched, so scrolling never re-lays out the tree). Pair with
 * `keepVisible` to scroll the focused item into view.
 */
export function ScrollBox(props: { height: Dim; scrollY?: number; children?: Child; style?: Style }): any {
	return h(
		"div",
		{
			style: {
				height: props.height,
				position: "relative",
				overflow: "scroll",
				scrollY: props.scrollY ?? 0,
				...props.style,
			},
		},
		props.children,
	);
}
