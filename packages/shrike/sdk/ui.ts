// Shrike UI kit: a small HTML/CSS subset that compiles to `shrike.ui` calls.
//
// Extensions write TSX (esbuild compiles it with `h` as the factory and
// `Fragment` for `<>...</>`) and describe layout with a CSS-like style object:
//
//   import { h, Fragment, render } from "@shrike/ui";
//
//   render(<div style={{ padding: 24, backgroundColor: "#0a0d12", borderRadius: 18 }}>
//     <div style={{ fontSize: 28, fontWeight: 700 }}>Hello</div>
//   </div>, x, y, W, H);
//
// `render()` lays the tree out and emits the same draw ops Core's overlay
// replays (`shrike.ui.rect` / `text` / ...). The dev server's browser preview
// implements the same `shrike.ui` functions, so the page and the game draw the
// same thing.
//
// Supported subset (everything else is ignored):
//   display: "block" | "flex" | "none"      flexDirection: "row" | "column"
//   justifyContent: "flex-start" | "center" | "flex-end" | "space-between"
//   alignItems: "flex-start" | "center" | "flex-end"
//   flexGrow, gap
//   position: "relative" | "absolute"; top / right / bottom / left
//   width / minWidth / maxWidth (number px or "50%"); height / minHeight / maxHeight (px numbers)
//   padding, paddingX, paddingY, paddingTop / Right / Bottom / Left
//   margin, marginX, marginY, marginTop / Right / Bottom / Left
//   backgroundColor, background: "linear-gradient(180deg, #a, #b)"
//   borderWidth, borderColor, borderRadius
//   color, fontSize, fontWeight, textAlign, lineHeight, opacity, overflow: "hidden"
//
// Colors: "#rgb", "#rrggbb", "#rrggbbaa", "rgb(r, g, b)", "rgba(r, g, b, a)" or
// a few names (white, black, transparent, red, green, blue, gray, orange,
// yellow).
//
// Layout is Taffy (`crates/shrike-layout`), the same engine the rasterizer
// measures text with, through `shrike.ui.layout`: `render()` sends the tree
// as JSON and gets every box and every wrapped line back. A tree that did not
// change since the last render is not sent again.

declare const shrike: {
	log(message: string): void;
	ui: {
		rect(x: number, y: number, w: number, h: number, r: number, g: number, b: number, a: number, rounding?: number): void;
		rectOutline(x: number, y: number, w: number, h: number, r: number, g: number, b: number, a: number, rounding?: number, thickness?: number): void;
		line(x1: number, y1: number, x2: number, y2: number, r: number, g: number, b: number, a: number, thickness?: number): void;
		gradient(x: number, y: number, w: number, h: number, r0: number, g0: number, b0: number, a0: number, r1: number, g1: number, b1: number, a1: number, dir?: number): void;
		clip(x: number, y: number, w: number, h: number): void;
		unclip(): void;
		text(x: number, y: number, text: string, size: number, r: number, g: number, b: number, a: number, align?: number, weight?: number): void;
		textMax(x: number, y: number, text: string, size: number, r: number, g: number, b: number, a: number, align?: number, weight?: number, maxWidth?: number): void;
		viewport(): number[];
		/** Taffy layout + font metrics (see `sdk/shrike.d.ts`). */
		layout(json: string): string;
		measureText(text: string, size: number, weight?: number): number;
	};
};

export type Dim = number | string;

export interface Style {
	display?: "block" | "flex" | "none";
	flexDirection?: "row" | "column";
	justifyContent?: "flex-start" | "center" | "flex-end" | "space-between";
	alignItems?: "flex-start" | "center" | "flex-end";
	flexGrow?: number;
	gap?: number;
	position?: "relative" | "absolute";
	top?: Dim;
	right?: Dim;
	bottom?: Dim;
	left?: Dim;
	width?: Dim;
	height?: Dim;
	minWidth?: Dim;
	minHeight?: Dim;
	maxWidth?: Dim;
	maxHeight?: Dim;
	padding?: Dim;
	paddingX?: Dim;
	paddingY?: Dim;
	paddingTop?: Dim;
	paddingRight?: Dim;
	paddingBottom?: Dim;
	paddingLeft?: Dim;
	margin?: Dim;
	marginX?: Dim;
	marginY?: Dim;
	marginTop?: Dim;
	marginRight?: Dim;
	marginBottom?: Dim;
	marginLeft?: Dim;
	backgroundColor?: string;
	background?: string;
	borderWidth?: number;
	borderColor?: string;
	borderRadius?: number;
	color?: string;
	fontSize?: number;
	fontWeight?: number;
	textAlign?: "left" | "center" | "right";
	lineHeight?: number;
	opacity?: number;
	overflow?: "visible" | "hidden";
}

export interface VNode {
	tag: string;
	style: Style;
	children: Child[];
}

export type Child = VNode | string | number | boolean | null | undefined | Child[];

/** `<>...</>`: renders its children without a wrapper box. */
export const Fragment = "#fragment";

type RGBA = [number, number, number, number];

/**
 * JSX factory. Elements are plain objects `{ tag, style, children }`; function
 * components are called with `{ ...props, children }`.
 */
export function h(type: any, props: any, ...kids: Child[]): any {
	const p = props || {};
	const kidsList = kids.length ? kids : p.children !== undefined ? [p.children] : [];
	const children = flatten(kidsList);
	if (typeof type === "function") {
		const out = type({ ...p, children });
		return out === undefined || out === null ? { tag: "div", style: {}, children: [] } : out;
	}
	return { tag: type === Fragment ? Fragment : String(type), style: p.style || {}, children } as VNode;
}

function flatten(items: Child[]): Child[] {
	const out: Child[] = [];
	const walk = (c: Child) => {
		if (c === null || c === undefined || typeof c === "boolean") return;
		if (Array.isArray(c)) {
			for (const x of c) walk(x);
			return;
		}
		out.push(c);
	};
	for (const c of items) walk(c);
	return out;
}

// ---------------------------------------------------------------------------
// colors and gradients
// ---------------------------------------------------------------------------

const NAMED: Record<string, RGBA> = {
	transparent: [0, 0, 0, 0],
	white: [1, 1, 1, 1],
	black: [0, 0, 0, 1],
	red: [1, 0, 0, 1],
	green: [0, 0.6, 0.2, 1],
	blue: [0.2, 0.4, 1, 1],
	gray: [0.5, 0.5, 0.5, 1],
	grey: [0.5, 0.5, 0.5, 1],
	orange: [1, 0.6, 0.1, 1],
	yellow: [1, 0.9, 0.2, 1],
};

const colorCache = new Map<string, RGBA>();

/** Parse a CSS color into `[r, g, b, a]` (0..1). Unknown colors are white. */
export function parseColor(input: string): RGBA {
	const key = input.trim().toLowerCase();
	const hit = colorCache.get(key);
	if (hit) return hit;
	let out: RGBA = [1, 1, 1, 1];
	const hex = (s: string) => parseInt(s, 16) / 255;
	if (NAMED[key]) {
		out = NAMED[key];
	} else if (key.startsWith("#")) {
		const h = key.slice(1);
		if (h.length === 3) out = [hex(h[0] + h[0]), hex(h[1] + h[1]), hex(h[2] + h[2]), 1];
		else if (h.length === 6) out = [hex(h.slice(0, 2)), hex(h.slice(2, 4)), hex(h.slice(4, 6)), 1];
		else if (h.length === 8) out = [hex(h.slice(0, 2)), hex(h.slice(2, 4)), hex(h.slice(4, 6)), hex(h.slice(6, 8))];
	} else {
		const m = key.match(/^rgba?\(([^)]+)\)$/);
		if (m) {
			const p = m[1].split(",").map((s) => parseFloat(s));
			out = [(p[0] ?? 0) / 255, (p[1] ?? 0) / 255, (p[2] ?? 0) / 255, p.length > 3 ? p[3] : 1];
		}
	}
	colorCache.set(key, out);
	return out;
}

interface Gradient {
	from: RGBA;
	to: RGBA;
	dir: number; // 0 horizontal (left -> right), 1 vertical (top -> bottom)
}

/** Split on commas that are not inside parentheses. */
function splitTop(text: string): string[] {
	const out: string[] = [];
	let depth = 0;
	let cur = "";
	for (const ch of text) {
		if (ch === "(") depth++;
		if (ch === ")") depth--;
		if (ch === "," && depth === 0) {
			out.push(cur);
			cur = "";
		} else cur += ch;
	}
	out.push(cur);
	return out.map((s) => s.trim());
}

/** `linear-gradient(180deg, #a, #b)` (180deg / to bottom = vertical). */
export function parseGradient(input: string): Gradient | null {
	const m = input.trim().match(/^linear-gradient\(([\s\S]+)\)$/);
	if (!m) return null;
	const parts = splitTop(m[1]);
	if (parts.length < 3) return null;
	const head = parts[0].toLowerCase();
	const dir = head === "180deg" || head === "to bottom" ? 1 : 0;
	return { from: parseColor(parts[1]), to: parseColor(parts[2]), dir };
}

// ---------------------------------------------------------------------------
// layout tree
// ---------------------------------------------------------------------------

interface Inherit {
	color: RGBA;
	fontSize: number;
	fontWeight: number;
	textAlign: "left" | "center" | "right";
	lineHeight: number;
}

interface LNode {
	style: Style;
	text: string;
	children: LNode[];
	x: number;
	y: number;
	w: number;
	h: number;
	pad: [number, number, number, number];
	mar: [number, number, number, number];
	opacity: number;
	color: RGBA;
	fontSize: number;
	fontWeight: number;
	textAlign: "left" | "center" | "right";
	lineHeight: number;
	lines: string[];
	lineH: number;
}

/** Resolve a dimension to px: a number is px, "50%" is relative to `base`. */
function px(v: Dim | undefined, base: number): number {
	if (v === undefined) return 0;
	if (typeof v === "number") return v;
	const t = v.trim();
	if (t.endsWith("%")) return (base * parseFloat(t)) / 100;
	return parseFloat(t) || 0;
}

function padOf(s: Style): [number, number, number, number] {
	const p = px(s.padding, 0);
	let [t, r, b, l] = [p, p, p, p];
	if (s.paddingX !== undefined) l = r = px(s.paddingX, 0);
	if (s.paddingY !== undefined) t = b = px(s.paddingY, 0);
	if (s.paddingTop !== undefined) t = px(s.paddingTop, 0);
	if (s.paddingRight !== undefined) r = px(s.paddingRight, 0);
	if (s.paddingBottom !== undefined) b = px(s.paddingBottom, 0);
	if (s.paddingLeft !== undefined) l = px(s.paddingLeft, 0);
	return [t, r, b, l];
}

function marOf(s: Style): [number, number, number, number] {
	const m = px(s.margin, 0);
	let [t, r, b, l] = [m, m, m, m];
	if (s.marginX !== undefined) l = r = px(s.marginX, 0);
	if (s.marginY !== undefined) t = b = px(s.marginY, 0);
	if (s.marginTop !== undefined) t = px(s.marginTop, 0);
	if (s.marginRight !== undefined) r = px(s.marginRight, 0);
	if (s.marginBottom !== undefined) b = px(s.marginBottom, 0);
	if (s.marginLeft !== undefined) l = px(s.marginLeft, 0);
	return [t, r, b, l];
}

const BASE_TEXT: Inherit = {
	color: [1, 1, 1, 1],
	fontSize: 16,
	fontWeight: 400,
	textAlign: "left",
	lineHeight: 1.3,
};

function makeNode(style: Style, opacity: number, inh: Inherit): LNode {
	return {
		style,
		text: "",
		children: [],
		x: 0,
		y: 0,
		w: 0,
		h: 0,
		pad: padOf(style),
		mar: marOf(style),
		opacity,
		color: inh.color,
		fontSize: inh.fontSize,
		fontWeight: inh.fontWeight,
		textAlign: inh.textAlign,
		lineHeight: inh.lineHeight,
		lines: [],
		lineH: 0,
	};
}

function buildChild(c: Child, opacity: number, inh: Inherit): LNode[] {
	if (typeof c === "string" || typeof c === "number") {
		const node = makeNode({}, opacity, inh);
		node.text = String(c);
		return [node];
	}
	if (Array.isArray(c)) return c.flatMap((k) => buildChild(k, opacity, inh));
	if (c === null || c === undefined || typeof c === "boolean") return [];
	const v = c as VNode;
	if (v.tag === Fragment) return v.children.flatMap((k) => buildChild(k, opacity, inh));
	const s = v.style || {};
	const op = opacity * (s.opacity === undefined ? 1 : s.opacity);
	const own: Inherit = {
		color: s.color ? parseColor(s.color) : inh.color,
		fontSize: s.fontSize === undefined ? inh.fontSize : s.fontSize,
		fontWeight: s.fontWeight === undefined ? inh.fontWeight : s.fontWeight,
		textAlign: s.textAlign === undefined ? inh.textAlign : s.textAlign,
		lineHeight: s.lineHeight === undefined ? inh.lineHeight : s.lineHeight,
	};
	const node = makeNode(s, op, own);
	let pending = "";
	const flush = () => {
		if (pending === "") return;
		const t = makeNode({}, op, own);
		t.text = pending;
		node.children.push(t);
		pending = "";
	};
	for (const k of v.children) {
		if (typeof k === "string" || typeof k === "number") {
			pending += String(k);
			continue;
		}
		flush();
		node.children.push(...buildChild(k, op, own));
	}
	flush();
	return [node];
}

// ---------------------------------------------------------------------------
// text measuring and layout (Taffy in Core, the same crate as wasm in the
// dev page): every render asks `shrike.ui.layout` for the boxes
// ---------------------------------------------------------------------------

/** Width of one line of text in px, in the face the rasterizer draws. */
export function textWidth(text: string, size: number, weight = 400): number {
	return shrike.ui.measureText(text, size, weightOf(weight));
}

/** UI weight for the layout crate: 0 regular, 1 semibold, 2 bold. */
function weightOf(weight: number): number {
	return weight >= 600 ? 2 : weight >= 500 ? 1 : 0;
}

/** A length in the layout crate's dialect: a px number or a "50%" string. */
function len(v: Dim | undefined): number | string | undefined {
	if (v === undefined) return undefined;
	if (typeof v === "number") return v;
	const t = v.trim();
	if (t.endsWith("%")) return t;
	return parseFloat(t) || 0;
}

/** The kit's style object in the layout crate's JSON dialect. */
function layoutStyle(node: LNode): Record<string, unknown> {
	const s = node.style;
	const flex = s.display === "flex";
	const dir = s.flexDirection ?? "row";
	const style: Record<string, unknown> = {
		display: flex ? "flex" : "block",
		// The kit's width includes padding (CSS border-box).
		boxSizing: "border-box",
		position: s.position === "absolute" ? "absolute" : "relative",
		flexDirection: dir,
		flexGrow: s.flexGrow ?? 0,
		margin: node.mar,
		padding: node.pad,
	};
	if (flex) {
		style.justifyContent = s.justifyContent ?? "flex-start";
		// A column's children fill the width (like blocks); a row's items
		// keep their own height.
		style.alignItems = s.alignItems ?? (dir === "row" ? "flex-start" : "stretch");
	}
	if (s.gap !== undefined) {
		style.rowGap = s.gap;
		style.columnGap = s.gap;
	}
	if (s.top !== undefined) style.top = len(s.top);
	if (s.right !== undefined) style.right = len(s.right);
	if (s.bottom !== undefined) style.bottom = len(s.bottom);
	if (s.left !== undefined) style.left = len(s.left);
	if (s.width !== undefined) style.width = len(s.width);
	if (s.minWidth !== undefined) style.minWidth = len(s.minWidth);
	if (s.maxWidth !== undefined) style.maxWidth = len(s.maxWidth);
	if (s.height !== undefined) style.height = len(s.height);
	if (s.minHeight !== undefined) style.minHeight = len(s.minHeight);
	if (s.maxHeight !== undefined) style.maxHeight = len(s.maxHeight);
	if (s.overflow === "hidden") style.overflow = "hidden";
	return style;
}

interface LayoutResult {
	b: number[][];
	t: (string[][] | null)[] | null;
	error?: string;
}

// The last request/answer: a screen whose tree did not change is not laid
// out again (the kit is immediate mode: it renders every frame).
let lastRequest = "";
let lastResult: LayoutResult | null = null;

/** Lay `root` out in the box `(w, h)`; fills in every node's box and lines. */
function layout(root: LNode, w: number, h: number): void {
	const nodes: LNode[] = [];
	const collect = (n: LNode) => {
		if (n.style.display === "none") return;
		nodes.push(n);
		if (n.text !== "") return;
		for (const k of n.children) collect(k);
	};
	collect(root);
	const index = new Map<LNode, number>();
	nodes.forEach((n, i) => index.set(n, i));
	const req: unknown[] = [];
	for (const n of nodes) {
		if (n.text !== "") {
			n.lineH = n.fontSize * n.lineHeight;
			req.push({ s: {}, t: n.text, fs: n.fontSize, fw: weightOf(n.fontWeight), lh: n.lineH });
		} else {
			const kids: number[] = [];
			for (const k of n.children) {
				const i = index.get(k);
				if (i !== undefined) kids.push(i);
			}
			req.push({ s: layoutStyle(n), c: kids });
		}
	}
	const request = JSON.stringify({ w, h, n: req });
	let result: LayoutResult;
	if (request === lastRequest && lastResult) {
		result = lastResult;
	} else {
		result = JSON.parse(shrike.ui.layout(request));
		if (!result || !result.b) {
			shrike.log("ui kit: layout failed: " + (result && result.error));
			return;
		}
		lastRequest = request;
		lastResult = result;
	}
	for (let i = 0; i < nodes.length; i++) {
		const b = result.b[i];
		if (!b) continue;
		const n = nodes[i];
		n.x = b[0];
		n.y = b[1];
		n.w = b[2];
		n.h = b[3];
		if (n.text !== "") {
			const lines = result.t ? result.t[i] : null;
			n.lines = lines && lines.length > 0 ? lines.map((l) => l[0]) : [n.text];
		}
	}
}

/** Shift every box from the root's space to the overlay's. */
function place(node: LNode, ox: number, oy: number): void {
	node.x += ox;
	node.y += oy;
	for (const k of node.children) place(k, ox, oy);
}

// ---------------------------------------------------------------------------
// draw
// ---------------------------------------------------------------------------

function emit(node: LNode): void {
	const s = node.style;
	const o = node.opacity;
	if (s.display === "none") return;

	const gradient = s.background ? parseGradient(s.background) : null;
	if (gradient) {
		shrike.ui.gradient(
			node.x,
			node.y,
			node.w,
			node.h,
			gradient.from[0],
			gradient.from[1],
			gradient.from[2],
			gradient.from[3] * o,
			gradient.to[0],
			gradient.to[1],
			gradient.to[2],
			gradient.to[3] * o,
			gradient.dir,
		);
	} else if (s.backgroundColor) {
		const c = parseColor(s.backgroundColor);
		shrike.ui.rect(node.x, node.y, node.w, node.h, c[0], c[1], c[2], c[3] * o, s.borderRadius ?? 0);
	}
	if (s.borderWidth && s.borderWidth > 0) {
		const c = parseColor(s.borderColor ?? "#ffffff");
		shrike.ui.rectOutline(node.x, node.y, node.w, node.h, c[0], c[1], c[2], c[3] * o, s.borderRadius ?? 0, s.borderWidth);
	}

	if (node.lines.length > 0) {
		const c = node.color;
		const align = node.textAlign === "center" ? 1 : node.textAlign === "right" ? 2 : 0;
		const cx = node.x + node.pad[3];
		const cw = Math.max(0, node.w - node.pad[3] - node.pad[1]);
		const x = align === 1 ? cx + cw / 2 : align === 2 ? cx + cw : cx;
		const weight = node.fontWeight >= 600 ? 2 : node.fontWeight >= 500 ? 1 : 0;
		for (let i = 0; i < node.lines.length; i++) {
			const line = node.lines[i];
			if (!line) continue;
			shrike.ui.text(x, node.y + node.pad[0] + i * node.lineH, line, node.fontSize, c[0], c[1], c[2], c[3] * o, align, weight);
		}
	}

	const clip = s.overflow === "hidden" && node.children.length > 0;
	if (clip) shrike.ui.clip(node.x, node.y, node.w, node.h);
	for (const k of node.children) emit(k);
	if (clip) shrike.ui.unclip();
}

/**
 * Lay `child` out in the box `(x, y, w, h)` and draw it through `shrike.ui`.
 * Call it from `shrike.onTick` whenever the UI is visible.
 */
export function render(child: Child, x: number, y: number, w: number, h: number): void {
	const root = makeNode({ width: w, height: h }, 1, BASE_TEXT);
	root.children.push(...buildChild(child, 1, BASE_TEXT));
	layout(root, w, h);
	place(root, x, y);
	emit(root);
}
