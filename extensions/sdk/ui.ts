// Kestrel UI Engine (codename) - Shrike Core's UI kit: a small HTML/CSS
// subset that compiles to `shrike.ui` calls.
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
//   color, fontSize, fontWeight, textAlign, lineHeight, opacity, translateX/Y,
//   overflow: "hidden" | "scroll" (scrollY/scrollX), ...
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
		gradient(x: number, y: number, w: number, h: number, r0: number, g0: number, b0: number, a0: number, r1: number, g1: number, b1: number, a1: number, dir?: number, rounding?: number): void;
		clip(x: number, y: number, w: number, h: number): void;
		unclip(): void;
		text(x: number, y: number, text: string, size: number, r: number, g: number, b: number, a: number, align?: number, weight?: number): void;
		textMax(x: number, y: number, text: string, size: number, r: number, g: number, b: number, a: number, align?: number, weight?: number, maxWidth?: number): void;
		viewport(): number[];
		image(id: string, x: number, y: number, w: number, h: number, alpha?: number): void;
		/** Taffy layout + font metrics (see `sdk/shrike.d.ts`). */
		layout(json: string): string;
		layoutFlat(nums: number[], texts: string[]): { ok: boolean; n?: number[]; t?: string[]; error?: string };
		measureText(text: string, size: number, weight?: number): number;
		/** A whole frame of draw ops in one call (see `sdk/shrike.d.ts`). */
		batch(nums: number[], texts: string[]): void;
	};
	/** Timed spans for the Flame view (Core records them around the draw). */
	spanBegin(name: string): void;
	spanEnd(): void;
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
	/** Draw-time offset of this node and its children; not part of layout. */
	translateX?: number;
	translateY?: number;
	/** `"scroll"`: clip the box and move the content by `scrollX` / `scrollY`. */
	overflow?: "visible" | "hidden" | "scroll";
	scrollX?: number;
	scrollY?: number;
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
// Elements are not VNode objects: `h` appends a record to these three
// parallel lists and returns its (negative) id, so a frame builds no
// per-element objects at all. `buildChild` reads them back.
const recTag: string[] = [];
const recStyle: Style[] = [];
const recKids: Child[][] = [];
// Bumped every time the lists are cleared: an id carries the generation it
// was created in, so a stale id can never resolve to a node of a later build.
let recGen = 0;
const REC_GEN = 1_000_000;

function record(tag: string, style: Style, children: Child[]): number {
	recTag.push(tag);
	recStyle.push(style);
	recKids.push(children);
	return -(recGen * REC_GEN + recTag.length);
}

export function h(type: any, props: any, ...kids: Child[]): any {
	const p = props || {};
	const kidsList = kids.length ? kids : p.children !== undefined ? [p.children] : [];
	const children = flatten(kidsList);
	if (typeof type === "function") {
		const out = type({ ...p, children });
		return out === undefined || out === null ? record("div", {}, []) : out;
	}
	return record(type === Fragment ? Fragment : String(type), p.style || {}, children);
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
	// Animated colours (fading alphas) create a new string every frame: keep
	// the cache from growing without bound.
	if (colorCache.size > 2048) colorCache.clear();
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
const gradientCache = new Map<string, Gradient | null>();

export function parseGradient(input: string): Gradient | null {
	const hit = gradientCache.get(input);
	if (hit !== undefined) return hit;
	const g = parseGradientUncached(input);
	if (gradientCache.size > 256) gradientCache.clear();
	gradientCache.set(input, g);
	return g;
}

function parseGradientUncached(input: string): Gradient | null {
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
	idx: number;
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

// Vertical metrics of the UI face (HarmonyOS Sans, per 1000 font units; the
// CJK fallback has the same ones). `CAP_TOP` is where the rasterizer's text
// `y` is: the top of the capitals (cap_ratio in crates/shrike-layout).
const FONT_ASCENT = 0.928;
const FONT_DESCENT = 0.244;
const CAP_TOP = 0.732;

/** Vertical metrics of the UI face, as fractions of the font size. */
export const FONT_METRICS = { ascent: FONT_ASCENT, descent: FONT_DESCENT, capTop: CAP_TOP, lineHeight: 1.3 } as const;

/**
 * The `y` to hand `shrike.ui.text` so `size` px text sits in a CSS line box
 * (height `lineHeight * size`) that starts at `top`: the half-leading above
 * the face's ascent, then the gap from the ascent down to the cap top, which
 * is where the rasterizer anchors the glyphs. The kit uses this for every
 * text node; code that draws text by hand can use it too.
 */
export function textTop(top: number, size: number, lineHeight: number = FONT_METRICS.lineHeight): number {
	return top + (lineHeight * size - (FONT_ASCENT + FONT_DESCENT) * size) / 2 + (FONT_ASCENT - CAP_TOP) * size;
}

/**
 * The `y` to hand `shrike.ui.text` so `size` px text is centred vertically in
 * `[top, top + height]` (a CSS line box centred in the box).
 */
export function textCenterY(top: number, height: number, size: number, lineHeight: number = FONT_METRICS.lineHeight): number {
	return textTop(top + (height - lineHeight * size) / 2, size, lineHeight);
}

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
		idx: -1,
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

function buildChild(c: Child, opacity: number, inh: Inherit, out: LNode[]): void {
	if (typeof c === "number" && c < 0) {
		// An element record from `h`.
		const raw = -c - 1;
		// A record from an earlier build (the lists are cleared after every
		// build): skip it instead of resolving it to a different node.
		if (Math.floor(raw / REC_GEN) !== recGen) return;
		const r = raw % REC_GEN;
		if (r < 0 || r >= recTag.length) return;
		const v = { tag: recTag[r], style: recStyle[r], children: recKids[r] } as VNode;
		buildNode(v, opacity, inh, out);
		return;
	}
	if (typeof c === "string" || typeof c === "number") {
		const node = makeNode({}, opacity, inh);
		node.text = String(c);
		out.push(node);
		return;
	}
	if (Array.isArray(c)) {
		for (const k of c) buildChild(k, opacity, inh, out);
		return;
	}
	if (c === null || c === undefined || typeof c === "boolean") return;
	const v = c as VNode;
	if (v.tag === Fragment) {
		for (const k of v.children) buildChild(k, opacity, inh, out);
		return;
	}
	buildNode(v, opacity, inh, out);
}

function buildNode(v: VNode, opacity: number, inh: Inherit, out: LNode[]): void {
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
	// Children go straight into the node's list (no per-child arrays, no
	// flatMap, no spread): the kit builds this tree on every frame.
	for (const k of v.children) {
		if (typeof k === "number" && k < 0) {
			flush();
			buildChild(k, op, own, node.children);
			continue;
		}
		if (typeof k === "string" || typeof k === "number") {
			pending += String(k);
			continue;
		}
		flush();
		buildChild(k, op, own, node.children);
	}
	flush();
	out.push(node);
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
	if (s.overflow === "hidden" || s.overflow === "scroll") style.overflow = "hidden";
	return style;
}

interface LayoutResult {
	ok: boolean;
	n?: number[];
	t?: string[];
	error?: string;
}

// The last request/answer: a screen whose tree did not change is not laid
// out again (the kit is immediate mode: it renders every frame).
let lastNums: number[] = [];
let lastTexts: string[] = [];
let lastResult: LayoutResult | null = null;
// Reused between frames: no fresh arrays for the request every time.
const reqNums: number[] = [];
const reqTexts: string[] = [];

const DIRS: Record<string, number> = { row: 0, column: 1, "row-reverse": 2, "column-reverse": 3 };
const JUSTIFY: Record<string, number> = {
	"flex-start": 0, start: 0, "flex-end": 1, end: 1, center: 2,
	"space-between": 3, "space-around": 4, "space-evenly": 5,
};
const ALIGN: Record<string, number> = {
	stretch: 0, "flex-start": 1, start: 1, "flex-end": 2, end: 2, center: 3, baseline: 4,
};

function codeOf(v: string | undefined, table: Record<string, number>, dflt: number): number {
	return v !== undefined && table[v] !== undefined ? table[v] : dflt;
}

/** A length as two numbers: kind (0 unset/auto, 1 px, 2 fraction) + value. */
function pushLen(out: number[], v: unknown): void {
	if (v === undefined) {
		out.push(0, 0);
		return;
	}
	if (typeof v === "number") {
		out.push(1, v);
		return;
	}
	const t = String(v).trim();
	if (t.endsWith("%")) {
		out.push(2, parseFloat(t) / 100);
		return;
	}
	out.push(1, parseFloat(t) || 0);
}

/** A margin/padding quad: kind (0 zero, 1 px) + value, four times. */
function pushQuad(out: number[], q: number[]): void {
	for (const v of q) out.push(v === 0 ? 0 : 1, v);
}

/** Lay `root` out in the box `(w, h)`; fills in every node's box and lines. */
function layout(root: LNode, w: number, h: number): void {
	shrike.spanBegin("kit.req");
	const nodes: LNode[] = [];
	const collect = (n: LNode) => {
		if (n.style.display === "none") return;
		nodes.push(n);
		if (n.text !== "") return;
		for (const k of n.children) collect(k);
	};
	collect(root);
	for (let i = 0; i < nodes.length; i++) nodes[i].idx = i;
	const nums = reqNums;
	const texts = reqTexts;
	nums.length = 0;
	texts.length = 0;
	nums.push(w, h, nodes.length);
	for (const n of nodes) {
		const s = n.style;
		const flex = s.display === "flex";
		const dir = s.flexDirection ?? "row";
		nums.push(
			n.text !== "" ? 1 : 0,
			flex ? 0 : 1,
			s.position === "absolute" ? 1 : 0,
			codeOf(dir, DIRS, 0),
			flex ? codeOf(s.justifyContent, JUSTIFY, 0) : 0,
			flex ? codeOf(s.alignItems, ALIGN, dir === "row" ? 1 : 0) : 0,
			s.overflow === "hidden" || s.overflow === "scroll" ? 1 : 0,
			s.flexGrow ?? 0,
		);
		pushQuad(nums, n.mar);
		pushQuad(nums, n.pad);
		pushLen(nums, s.top);
		pushLen(nums, s.right);
		pushLen(nums, s.bottom);
		pushLen(nums, s.left);
		pushLen(nums, s.width);
		pushLen(nums, s.height);
		pushLen(nums, s.minWidth);
		pushLen(nums, s.minHeight);
		pushLen(nums, s.maxWidth);
		pushLen(nums, s.maxHeight);
		nums.push(s.gap ?? 0);
		if (n.text !== "") {
			n.lineH = n.fontSize * n.lineHeight;
			texts.push(n.text);
			// size, weight, line height, text index, no children
			nums.push(n.fontSize, weightOf(n.fontWeight), n.lineH, texts.length - 1, 0);
		} else {
			const kids: number[] = [];
			for (const k of n.children) {
				if (k.idx >= 0) kids.push(k.idx);
			}
			nums.push(kids.length);
			for (const k of kids) nums.push(k);
		}
	}
	shrike.spanEnd();
	let same = lastResult !== null && texts.length === lastTexts.length && nums.length === lastNums.length;
	if (same) {
		for (let i = 0; i < nums.length; i++) {
			if (nums[i] !== lastNums[i]) {
				same = false;
				break;
			}
		}
	}
	if (same) {
		for (let i = 0; i < texts.length; i++) {
			if (texts[i] !== lastTexts[i]) {
				same = false;
				break;
			}
		}
	}
	let result: LayoutResult;
	if (same && lastResult) {
		result = lastResult;
	} else {
		shrike.spanBegin("kit.layout");
		result = shrike.ui.layoutFlat(nums, texts);
		shrike.spanEnd();
		if (!result || !result.ok || !result.n) {
			shrike.log("ui kit: layout failed: " + (result && result.error));
			return;
		}
		lastNums = nums.slice();
		lastTexts = texts.slice();
		lastResult = result;
	}
	const flat = result.n;
	if (!flat) return;
	let at = 1;
	for (let i = 0; i < nodes.length; i++, at += 4) {
		const n = nodes[i];
		n.x = flat[at];
		n.y = flat[at + 1];
		n.w = flat[at + 2];
		n.h = flat[at + 3];
	}
	const lines = result.t ?? [];
	let li = 0;
	for (let i = 0; i < nodes.length; i++) {
		const n = nodes[i];
		if (n.text === "") continue;
		const cnt = flat[at];
		at += 1;
		const out: string[] = [];
		for (let k = 0; k < cnt; k++) {
			out.push(lines[li++]);
			at += 1;
		}
		n.lines = out.length > 0 ? out : [n.text];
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

// One frame's ops, collected as the flat number list of `shrike.ui.batch`
// (codes in `shrike.d.ts`): `emit` appends, `render` flushes them with a
// single call. The per-op `shrike.ui.*` calls would take a lock and allocate
// an array in Rust for every op of the frame.
let opNums: number[] = [];
let opTexts: string[] = [];
// The nodes of the frame that carry a draw-time field (`opacity`,
// `translateX/Y`, `scrollX/Y`) and their values at the last emit: when a
// cached tree's values did not change, the ops built last time are sent
// again without walking the tree.
let dynNodes: Style[] = [];
let dynVals: number[] = [];

function emit(node: LNode, dx = 0, dy = 0, parentOpacity = 1): void {
	const s = node.style;
	// Opacity is resolved here from the ancestor chain rather than baked in by
	// `buildChild`: a cached tree (see `render`) can fade in or out by changing
	// `style.opacity` without being rebuilt.
	const ownOpacity = s.opacity === undefined ? 1 : s.opacity;
	const o = parentOpacity * ownOpacity;
	if (s.display === "none") return;
	// `translateX/Y` move the node and everything inside it at draw time only:
	// layout (and its JSON round trip) stays as it was, so an animated
	// transform costs nothing but the draw ops.
	const tx = s.translateX ?? 0;
	const ty = s.translateY ?? 0;
	if (s.opacity !== undefined || s.translateX !== undefined || s.translateY !== undefined || s.scrollX !== undefined || s.scrollY !== undefined) {
		dynNodes.push(s);
		dynVals.push(ownOpacity, tx, ty, s.scrollX ?? 0, s.scrollY ?? 0);
	}
	const x = node.x + dx + tx;
	const y = node.y + dy + ty;

	const gradient = s.background ? parseGradient(s.background) : null;
	if (gradient) {
		opNums.push(
			3,
			x,
			y,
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
			s.borderRadius ?? 0,
		);
	} else if (s.backgroundColor) {
		const c = parseColor(s.backgroundColor);
		opNums.push(0, x, y, node.w, node.h, c[0], c[1], c[2], c[3] * o, s.borderRadius ?? 0);
	}
	if (s.borderWidth && s.borderWidth > 0) {
		const c = parseColor(s.borderColor ?? "#ffffff");
		opNums.push(1, x, y, node.w, node.h, c[0], c[1], c[2], c[3] * o, s.borderRadius ?? 0, s.borderWidth);
	}

	if (node.lines.length > 0) {
		const c = node.color;
		const align = node.textAlign === "center" ? 1 : node.textAlign === "right" ? 2 : 0;
		const cx = x + node.pad[3];
		const cw = Math.max(0, node.w - node.pad[3] - node.pad[1]);
		const tx0 = align === 1 ? cx + cw / 2 : align === 2 ? cx + cw : cx;
		const weight = node.fontWeight >= 600 ? 2 : node.fontWeight >= 500 ? 1 : 0;
		// The rasterizer puts the top of the capitals at the text's `y`, and a
		// line box is `lineH` tall (1.3 x size by default): `textTop` puts the
		// glyphs where CSS would with the face's ascent / descent.
		const top = textTop(y + node.pad[0], node.fontSize, node.lineHeight);
		for (let i = 0; i < node.lines.length; i++) {
			const line = node.lines[i];
			if (!line) continue;
			opNums.push(6, tx0, top + i * node.lineH, node.fontSize, c[0], c[1], c[2], c[3] * o, align, weight);
			opTexts.push(line);
		}
	}

	// `overflow: "scroll"`: clip the box and shift the content by the scroll
	// offsets (also draw time only: scrolling never re-lays out the tree).
	const scroll = s.overflow === "scroll";
	const clip = (s.overflow === "hidden" || scroll) && node.children.length > 0;
	if (clip) opNums.push(4, x, y, node.w, node.h);
	const cx = dx + tx - (scroll ? (s.scrollX ?? 0) : 0);
	const cy = dy + ty - (scroll ? (s.scrollY ?? 0) : 0);
	for (const k of node.children) emit(k, cx, cy, o);
	if (clip) opNums.push(5);
}

/**
 * The scroll offset that keeps the item `[itemTop, itemTop + itemHeight]` of
 * a scroll box `viewHeight` tall in view: scrolls just enough in either
 * direction, then clamps to `0..maxScroll`.
 */
export function keepVisible(
	scroll: number,
	itemTop: number,
	itemHeight: number,
	viewHeight: number,
	maxScroll: number = Infinity,
): number {
	let s = scroll;
	if (itemTop < s) s = itemTop;
	if (itemTop + itemHeight > s + viewHeight) s = itemTop + itemHeight - viewHeight;
	return Math.min(Math.max(0, s), Math.max(0, maxScroll));
}

/**
 * Lay `child` out in the box `(x, y, w, h)` and draw it through `shrike.ui`.
 * Call it from `shrike.onTick` whenever the UI is visible.
 *
 * `key` (optional) is the identity of the tree: when it is the same string and
 * the box is unchanged, the previous tree is drawn again as is — no rebuild,
 * no layout, no JSON. A cached tree still resolves `translateX/Y`, `opacity`
 * and `scrollX/Y` at draw time, so those can be animated in place by mutating
 * the `style` objects of the tree; while they do not change, the ops built
 * last time are sent again without walking the tree. Anything else (text,
 * sizes, structure, colours) needs a new `key`.
 */
let cachedKey: string | undefined;
let cachedRoot: LNode | null = null;
let cachedBox: [number, number, number, number] = [0, 0, 0, 0];
let cachedNums: number[] = [];
let cachedTexts: string[] = [];
// Per-frame hooks of the cached tree: components whose animation is draw-time
// (the TabBar's sliding pill) register one while the tree is built; it runs
// before every frame so their style objects follow the tween without a rebuild.
let cachedHooks: (() => void)[] = [];
let buildingHooks: (() => void)[] = [];

/**
 * Run `fn` before every `render` of the cached tree. Components call this
 * while they are built (building a component means calling its function, which
 * happens before `render`); the hooks registered since the last render belong
 * to the tree the next `render` builds. Frames rendered without a `key` are
 * not cached, so their hooks are dropped.
 */
export function onFrame(fn: () => void): void {
	buildingHooks.push(fn);
}

/** Walk the tree: fills `opNums` / `opTexts` and records the draw-time fields. */
function emitFrame(root: LNode): void {
	opNums = [];
	opTexts = [];
	dynNodes = [];
	dynVals = [];
	emit(root);
}

/** True when the draw-time fields of the tree still hold the values `dynVals` recorded. */
function drawTimeUnchanged(): boolean {
	for (let i = 0, j = 0; i < dynNodes.length; i++, j += 5) {
		const s = dynNodes[i];
		if ((s.opacity === undefined ? 1 : s.opacity) !== dynVals[j]) return false;
		if ((s.translateX ?? 0) !== dynVals[j + 1]) return false;
		if ((s.translateY ?? 0) !== dynVals[j + 2]) return false;
		if ((s.scrollX ?? 0) !== dynVals[j + 3]) return false;
		if ((s.scrollY ?? 0) !== dynVals[j + 4]) return false;
	}
	return true;
}

/** Remember the ops just sent, so the next frame can send them again as they are. */
function cacheOps(): void {
	cachedNums = opNums;
	cachedTexts = opTexts;
	opNums = [];
	opTexts = [];
}

export function render(child: Child, x: number, y: number, w: number, h: number, key?: string): void {
	if (
		key !== undefined &&
		cachedRoot &&
		key === cachedKey &&
		x === cachedBox[0] &&
		y === cachedBox[1] &&
		w === cachedBox[2] &&
		h === cachedBox[3]
	) {
		for (const hook of cachedHooks) hook();
		// The tree was not rebuilt: anything registered for a new build is not
		// part of this frame.
		buildingHooks = [];
		if (cachedNums.length > 0 && drawTimeUnchanged()) {
			shrike.ui.batch(cachedNums, cachedTexts);
			return;
		}
		shrike.spanBegin("kit.emit");
		emitFrame(cachedRoot);
		shrike.spanEnd();
		shrike.spanBegin("kit.batch");
		shrike.ui.batch(opNums, opTexts);
		shrike.spanEnd();
		cacheOps();
		return;
	}
	shrike.spanBegin("kit.build");
	const root = makeNode({ width: w, height: h }, 1, BASE_TEXT);
	buildChild(child, 1, BASE_TEXT, root.children);
	// The records are only needed until the build is done: clear them so the
	// lists stay small however many trees a session builds.
	recTag.length = 0;
	recStyle.length = 0;
	recKids.length = 0;
	recGen++;
	shrike.spanEnd();
	layout(root, w, h);
	place(root, x, y);
	shrike.spanBegin("kit.emit");
	emitFrame(root);
	shrike.spanEnd();
	shrike.spanBegin("kit.batch");
	shrike.ui.batch(opNums, opTexts);
	shrike.spanEnd();
	if (key !== undefined) {
		cachedKey = key;
		cachedRoot = root;
		cachedBox = [x, y, w, h];
		cachedHooks = buildingHooks;
		cacheOps();
	} else {
		opNums = [];
		opTexts = [];
		dynNodes = [];
		dynVals = [];
		// A frame without a key is not cached: drop the cache, so a later keyed
		// render cannot reuse ops built before this frame.
		cachedRoot = null;
		cachedKey = undefined;
		cachedNums = [];
		cachedTexts = [];
		cachedHooks = [];
	}
	buildingHooks = [];
}

// Components and the tiny store built on top of the kit.
export * from "./components.ts";
