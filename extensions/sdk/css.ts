// Shrike CSS engine: parses `<style>` text, matches selectors against the
// retained element tree and cascades declarations into computed styles.
//
// Selectors: tag, .class, #id, [attr], [attr=value] (and ~=, |=, ^=, $=, *=),
// `*`, the descendant and child (`>`) combinators, selector lists, and the
// pseudo-classes :first-child, :last-child, :nth-child(...) and :not(...).
// Pointer pseudo-classes (:hover, :active, :focus) never match: the phone
// display has no pointer.
//
// Declarations: every layout property the layout crate understands, the paint
// properties the renderer draws (background-color, background:
// linear-gradient(...), border, border-radius, color, font-size, font-weight,
// text-align, line-height, opacity), text layout (letter-spacing,
// white-space: nowrap, text-overflow: ellipsis, max-lines), the draw-time
// transform translateX()/translateY() and the shorthands margin, padding,
// border, border-radius, background, gap and flex. color, font-size,
// font-weight, text-align and line-height inherit.
//
// `registerCss(css, { strict: true })` makes the parser throw on anything it
// cannot honour (an unknown property, an unsupported transform) instead of
// skipping it: the extension's stylesheet fails on load rather than doing
// nothing on the first frame.

export type RGBA = [number, number, number, number];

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

/** `linear-gradient(180deg, #a, #b)` (180deg / to bottom = vertical). */
export function parseGradient(input: string): { from: RGBA; to: RGBA; dir: number } | null {
	const m = input.trim().match(/^linear-gradient\(([\s\S]+)\)$/);
	if (!m) return null;
	const parts = splitTop(m[1]);
	if (parts.length < 3) return null;
	const head = parts[0].toLowerCase();
	const dir = head === "180deg" || head === "to bottom" ? 1 : 0;
	return { from: parseColor(parts[1]), to: parseColor(parts[2]), dir };
}

interface AttrSel {
	name: string;
	op: string;
	value: string;
}

type Pseudo =
	| { kind: "first-child" }
	| { kind: "last-child" }
	| { kind: "nth-child"; n: number }
	| { kind: "not"; inner: Compound }
	| { kind: "never" };

interface Compound {
	tag: string;
	id: string;
	classes: string[];
	attrs: AttrSel[];
	pseudos: Pseudo[];
}

interface Complex {
	parts: Compound[];
	combs: string[];
}

export interface Decl {
	prop: string;
	value: string;
}

export interface Rule {
	selectors: Complex[];
	decls: Decl[];
	order: number;
	spec: [number, number, number];
}

/** What the cascade needs from an element. */
export interface ElLike {
	kind?: string;
	tag: string;
	attrs: Record<string, string>;
	classes: Set<string>;
	inlineStyle: string | null;
	styleObj: Record<string, any> | null;
	parent: ElLike | null;
	children: ElLike[];
}

export interface Computed {
	display: string;
	position: string;
	top: string;
	right: string;
	bottom: string;
	left: string;
	width: string;
	height: string;
	minWidth: string;
	minHeight: string;
	maxWidth: string;
	maxHeight: string;
	aspectRatio: number;
	margin: [string, string, string, string];
	padding: [string, string, string, string];
	borderWidth: [number, number, number, number];
	borderColor: RGBA | null;
	borderRadius: number;
	backgroundColor: RGBA | null;
	backgroundImage: { from: RGBA; to: RGBA; dir: number } | null;
	boxSizing: string;
	overflow: string;
	flexDirection: string;
	flexWrap: string;
	justifyContent: string;
	alignItems: string;
	alignSelf: string;
	rowGap: string;
	columnGap: string;
	flexGrow: number;
	flexShrink: number;
	flexBasis: string;
	color: RGBA;
	fontSize: number;
	fontWeight: number;
	textAlign: string;
	/** Resolved line box height in px (`fontSize * 1.3` unless set). */
	lineHeight: number;
	/** A `line-height` declaration in px (0 = `normal`), inherited as px. */
	lineHeightPx: number;
	opacity: number;
	/** Extra advance after every character, px (CSS letter-spacing). */
	letterSpacing: number;
	/** "clip" | "ellipsis" */
	textOverflow: string;
	/** 0 = no limit (CSS max-lines). */
	maxLines: number;
	/** "normal" | "nowrap" */
	whiteSpace: string;
	/** Draw-time offset of `transform: translateX()/translateY()`, px. */
	translateX: number;
	translateY: number;
	/** `overflow: scroll` offsets (the kit's `scrollX` / `scrollY`). */
	scrollX: number;
	scrollY: number;
}

// ---------------------------------------------------------------------------
// parsing
// ---------------------------------------------------------------------------

const rules: Rule[] = [];
let nextOrder = 0;

/** Every longhand the cascade understands (shorthands expand into these). */
const LONGHANDS = new Set([
	"display",
	"position",
	"top",
	"right",
	"bottom",
	"left",
	"width",
	"height",
	"min-width",
	"min-height",
	"max-width",
	"max-height",
	"aspect-ratio",
	"margin-top",
	"margin-right",
	"margin-bottom",
	"margin-left",
	"padding-top",
	"padding-right",
	"padding-bottom",
	"padding-left",
	"border-top-width",
	"border-right-width",
	"border-bottom-width",
	"border-left-width",
	"border-color",
	"border-radius",
	"background-color",
	"background-image",
	"color",
	"font-size",
	"font-weight",
	"text-align",
	"line-height",
	"opacity",
	"overflow",
	"overflow-x",
	"overflow-y",
	"box-sizing",
	"flex-direction",
	"flex-wrap",
	"justify-content",
	"align-items",
	"align-self",
	"row-gap",
	"column-gap",
	"flex-grow",
	"flex-shrink",
	"flex-basis",
	"letter-spacing",
	"text-overflow",
	"white-space",
	"max-lines",
	"transform",
]);

const SHORTHANDS = new Set(["margin", "padding", "border", "border-width", "border-radius", "background", "gap", "flex"]);

export interface CssOptions {
	/** Throw on a property, selector or value the engine cannot honour. */
	strict?: boolean;
}

/** Parse a stylesheet and add its rules to the registry. */
export function registerCss(css: string, options: CssOptions = {}): void {
	for (const rule of parseCss(css, options)) rules.push(rule);
	styleCache.clear();
	cacheGen++;
	cachePrefix = cacheGen + "|";
}

/** Parse a stylesheet into rules (also used by tests). */
export function parseCss(css: string, options: CssOptions = {}): Rule[] {
	const strict = options.strict === true;
	const out: Rule[] = [];
	const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
	let i = 0;
	while (i < text.length) {
		const open = text.indexOf("{", i);
		if (open < 0) break;
		const prelude = text.slice(i, open).trim();
		const close = matchBrace(text, open);
		if (close < 0) break;
		const body = text.slice(open + 1, close);
		i = close + 1;
		if (!prelude || prelude.startsWith("@")) {
			// @media, @keyframes, ... are not supported: a strict sheet may
			// not rely on them.
			if (strict && prelude && !prelude.startsWith("@charset")) throw new Error("css: unsupported at-rule '" + prelude + "'");
			continue;
		}
		const selectors = parseSelectorList(prelude);
		if (selectors.length === 0) {
			if (strict) throw new Error("css: unsupported selector '" + prelude + "'");
			continue;
		}
		const decls = parseDecls(body);
		if (strict) for (const d of decls) checkStrict(d, prelude);
		if (decls.length === 0) continue;
		let spec: [number, number, number] = [0, 0, 0];
		for (const s of selectors) spec = maxSpec(spec, specificity(s));
		out.push({ selectors, decls, order: nextOrder++, spec });
	}
	return out;
}

/** Strict mode: the property must be one the cascade applies, and a
 * transform must be one the kit can draw (translateX / translateY). */
function checkStrict(d: Decl, selector: string): void {
	const where = " in '" + selector + "'";
	if (!LONGHANDS.has(d.prop) && !SHORTHANDS.has(d.prop)) {
		throw new Error("css: unsupported property '" + d.prop + "'" + where);
	}
	if (d.prop === "transform") {
		const v = d.value.trim();
		if (v === "none") return;
		for (const part of v.split(/\s+/)) {
			if (!/^translate[XY]\(-?[\d.]+(px)?\)$/.test(part)) {
				throw new Error("css: unsupported transform '" + d.value + "'" + where);
			}
		}
	}
	if (d.prop === "overflow" || d.prop === "overflow-x" || d.prop === "overflow-y") {
		const v = d.value.trim().toLowerCase();
		if (v !== "visible" && v !== "hidden" && v !== "scroll") throw new Error("css: unsupported overflow '" + d.value + "'" + where);
	}
}

function matchBrace(text: string, open: number): number {
	let depth = 0;
	for (let i = open; i < text.length; i++) {
		if (text[i] === "{") depth++;
		else if (text[i] === "}") {
			depth--;
			if (depth === 0) return i;
		}
	}
	return -1;
}

/** `a, b` split at top-level commas. */
export function splitTop(text: string): string[] {
	const out: string[] = [];
	let depth = 0;
	let cur = "";
	for (const ch of text) {
		if (ch === "(" || ch === "[") depth++;
		else if (ch === ")" || ch === "]") depth--;
		if (ch === "," && depth === 0) {
			out.push(cur);
			cur = "";
		} else cur += ch;
	}
	out.push(cur);
	return out.map((s) => s.trim()).filter((s) => s.length > 0);
}

export function parseDecls(body: string): Decl[] {
	const out: Decl[] = [];
	for (const raw of body.split(";")) {
		const text = raw.trim();
		if (!text) continue;
		const colon = text.indexOf(":");
		if (colon < 0) continue;
		const prop = text.slice(0, colon).trim().toLowerCase();
		let value = text.slice(colon + 1).trim();
		value = value.replace(/\s*!important\s*$/i, "");
		if (prop && value) out.push({ prop, value });
	}
	return out;
}

function parseSelectorList(prelude: string): Complex[] {
	const out: Complex[] = [];
	for (const part of splitTop(prelude)) {
		const c = parseComplex(part);
		if (c) out.push(c);
	}
	return out;
}

function readIdent(s: string, i: number): string {
	let j = i;
	while (j < s.length && /[A-Za-z0-9_-]/.test(s[j])) j++;
	return s.slice(i, j);
}

function parseComplex(src: string): Complex | null {
	const parts: Compound[] = [];
	const combs: string[] = [];
	let i = 0;
	let comb = "";
	while (i < src.length) {
		while (i < src.length && /\s/.test(src[i])) i++;
		if (i >= src.length) break;
		if (src[i] === ">") {
			comb = ">";
			i++;
			continue;
		}
		if (src[i] === "+" || src[i] === "~") return null;
		if (parts.length > 0) combs.push(comb === ">" ? ">" : " ");
		comb = "";
		const c: Compound = { tag: "", id: "", classes: [], attrs: [], pseudos: [] };
		while (i < src.length && !/\s/.test(src[i]) && src[i] !== ">") {
			const ch = src[i];
			if (ch === "*") i++;
			else if (ch === ".") {
				i++;
				const name = readIdent(src, i);
				if (!name) return null;
				c.classes.push(name);
				i += name.length;
			} else if (ch === "#") {
				i++;
				const name = readIdent(src, i);
				if (!name) return null;
				c.id = name;
				i += name.length;
			} else if (ch === "[") {
				const end = src.indexOf("]", i);
				if (end < 0) return null;
				const attr = parseAttr(src.slice(i + 1, end));
				if (!attr) return null;
				c.attrs.push(attr);
				i = end + 1;
			} else if (ch === ":") {
				if (src[i + 1] === ":") return null; // ::before, ::after
				i++;
				const name = readIdent(src, i).toLowerCase();
				if (!name) return null;
				i += name.length;
				let arg = "";
				if (src[i] === "(") {
					const end = src.indexOf(")", i);
					if (end < 0) return null;
					arg = src.slice(i + 1, end).trim();
					i = end + 1;
				}
				c.pseudos.push(parsePseudo(name, arg));
			} else {
				const tag = readIdent(src, i);
				if (!tag) return null;
				c.tag = tag.toLowerCase();
				i += tag.length;
			}
		}
		parts.push(c);
	}
	if (parts.length === 0) return null;
	return { parts, combs };
}

function parseAttr(inner: string): AttrSel | null {
	const m = inner.trim().match(/^([\w-]+)\s*(?:([~|^$*]?=)\s*(.*))?$/);
	if (!m) return null;
	let value = (m[3] ?? "").trim();
	if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
		value = value.slice(1, -1);
	}
	return { name: m[1], op: m[2] ?? "", value };
}

function parsePseudo(name: string, arg: string): Pseudo {
	switch (name) {
		case "first-child":
			return { kind: "first-child" };
		case "last-child":
			return { kind: "last-child" };
		case "nth-child": {
			const a = arg.toLowerCase();
			if (a === "odd") return { kind: "nth-child", n: 1 };
			if (a === "even") return { kind: "nth-child", n: 2 };
			const n = parseInt(a, 10);
			return Number.isFinite(n) && n > 0 ? { kind: "nth-child", n } : { kind: "never" };
		}
		case "not": {
			const inner = parseComplex(arg);
			return inner && inner.parts.length === 1 ? { kind: "not", inner: inner.parts[0] } : { kind: "never" };
		}
		default:
			return { kind: "never" };
	}
}

function specificity(cx: Complex): [number, number, number] {
	let a = 0;
	let b = 0;
	let c = 0;
	for (const part of cx.parts) {
		if (part.id) a++;
		b += part.classes.length + part.attrs.length;
		for (const p of part.pseudos) {
			if (p.kind === "not") {
				const s = specificity({ parts: [p.inner], combs: [] });
				a += s[0];
				b += s[1];
				c += s[2];
			} else if (p.kind !== "never") b++;
		}
		if (part.tag) c++;
	}
	return [a, b, c];
}

function maxSpec(x: [number, number, number], y: [number, number, number]): [number, number, number] {
	return cmpSpec(x, y) >= 0 ? x : y;
}

function cmpSpec(x: [number, number, number], y: [number, number, number]): number {
	return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

// ---------------------------------------------------------------------------
// matching
// ---------------------------------------------------------------------------

function matchCompound(c: Compound, el: ElLike): boolean {
	if (c.tag && c.tag !== el.tag) return false;
	if (c.id && el.attrs.id !== c.id) return false;
	for (const cls of c.classes) if (!el.classes.has(cls)) return false;
	for (const a of c.attrs) {
		const v = el.attrs[a.name];
		if (v === undefined) return false;
		if (!a.op) continue;
		if (a.op === "=" && v !== a.value) return false;
		if (a.op === "~=" && !v.split(/\s+/).includes(a.value)) return false;
		if (a.op === "^=" && !v.startsWith(a.value)) return false;
		if (a.op === "$=" && !v.endsWith(a.value)) return false;
		if (a.op === "*=" && !v.includes(a.value)) return false;
		if (a.op === "|=" && v !== a.value && !v.startsWith(a.value + "-")) return false;
	}
	for (const p of c.pseudos) {
		if (!matchPseudo(p, el)) return false;
	}
	return true;
}

function siblings(el: ElLike): ElLike[] {
	if (!el.parent) return [el];
	return el.parent.children.filter((c) => c.kind !== "text" && c.kind !== "comment");
}

function matchPseudo(p: Pseudo, el: ElLike): boolean {
	switch (p.kind) {
		case "never":
			return false;
		case "first-child":
			return siblings(el)[0] === el;
		case "last-child": {
			const s = siblings(el);
			return s[s.length - 1] === el;
		}
		case "nth-child": {
			const index = siblings(el).indexOf(el) + 1;
			return index > 0 && index % p.n === 1;
		}
		case "not":
			return !matchCompound(p.inner, el);
	}
}

function matchComplex(cx: Complex, el: ElLike): boolean {
	const last = cx.parts.length - 1;
	let node: ElLike | null = el;
	if (!matchCompound(cx.parts[last], node)) return false;
	for (let k = last - 1; k >= 0; k--) {
		if (cx.combs[k] === ">") {
			node = node.parent;
			if (!node || !matchCompound(cx.parts[k], node)) return false;
		} else {
			node = node.parent;
			while (node && !matchCompound(cx.parts[k], node)) node = node.parent;
			if (!node) return false;
		}
	}
	return true;
}

// ---------------------------------------------------------------------------
// cascade
// ---------------------------------------------------------------------------

const QUAD = ["top", "right", "bottom", "left"];

function splitWs(v: string): string[] {
	return v.trim().split(/\s+/).filter((s) => s.length > 0);
}

/** Shorthand -> longhand declarations. */
function expand(prop: string, value: string, out: Map<string, string>): void {
	switch (prop) {
		case "margin":
		case "padding": {
			const t = splitWs(value);
			if (t.length === 0) return;
			const v = [t[0], t[1] ?? t[0], t[2] ?? t[0], t[3] ?? t[1] ?? t[0]];
			for (let i = 0; i < 4; i++) out.set(`${prop}-${QUAD[i]}`, v[i]);
			return;
		}
		case "border": {
			const t = splitWs(value);
			let width = "";
			let color = "";
			for (const tok of t) {
				if (/^(solid|dashed|dotted|none|double|inset|outset|groove|ridge|hidden)$/i.test(tok)) continue;
				if (/^(\d|\.\d)/.test(tok) || /^(thin|medium|thick)$/i.test(tok)) {
					width = /^thin$/i.test(tok) ? "1px" : /^medium$/i.test(tok) ? "3px" : /^thick$/i.test(tok) ? "5px" : tok;
				} else color = tok;
			}
			if (width) for (const side of QUAD) out.set(`border-${side}-width`, width);
			if (color) out.set("border-color", color);
			return;
		}
		case "border-width": {
			// `border-width: 2px` / `1px 2px 3px 4px` -> border-<side>-width.
			const t = splitWs(value);
			if (t.length === 0) return;
			const v = [t[0], t[1] ?? t[0], t[2] ?? t[0], t[3] ?? t[1] ?? t[0]];
			for (let i = 0; i < 4; i++) out.set(`border-${QUAD[i]}-width`, v[i]);
			return;
		}
		case "border-radius": {
			// One radius only (the renderer draws a uniform rounding): the
			// first value wins.
			const t = splitWs(value);
			if (t.length === 0) return;
			out.set("border-radius", t[0]);
			return;
		}
		case "background": {
			if (/gradient\(/i.test(value)) out.set("background-image", value);
			else out.set("background-color", value);
			return;
		}
		// The kit's own axis shorthands, when they arrive through an inline
		// style object (`paddingX: 24`): the stylesheet itself must use the
		// standard longhands (strict mode rejects these names there).
		case "padding-x":
			out.set("padding-left", value);
			out.set("padding-right", value);
			return;
		case "padding-y":
			out.set("padding-top", value);
			out.set("padding-bottom", value);
			return;
		case "margin-x":
			out.set("margin-left", value);
			out.set("margin-right", value);
			return;
		case "margin-y":
			out.set("margin-top", value);
			out.set("margin-bottom", value);
			return;
		case "gap": {
			const t = splitWs(value);
			if (t.length === 0) return;
			out.set("row-gap", t[0]);
			out.set("column-gap", t[1] ?? t[0]);
			return;
		}
		case "flex": {
			const v = value.trim().toLowerCase();
			if (v === "none") {
				out.set("flex-grow", "0");
				out.set("flex-shrink", "0");
				out.set("flex-basis", "auto");
			} else if (v === "auto") {
				out.set("flex-grow", "1");
				out.set("flex-shrink", "1");
				out.set("flex-basis", "auto");
			} else {
				const t = splitWs(value);
				if (t.length === 1) {
					out.set("flex-grow", t[0]);
					out.set("flex-shrink", "1");
					out.set("flex-basis", "0px");
				} else if (t.length === 2) {
					out.set("flex-grow", t[0]);
					out.set("flex-shrink", /^\d/.test(t[1]) ? t[1] : "1");
					if (!/^\d/.test(t[1])) out.set("flex-basis", t[1]);
				} else if (t.length >= 3) {
					out.set("flex-grow", t[0]);
					out.set("flex-shrink", t[1]);
					out.set("flex-basis", t[2]);
				}
			}
			return;
		}
		default:
			out.set(prop, value);
	}
}

/** Length normalised to `px`, `%` or `auto`; `em` resolves against `em`. */
function normLen(value: string, em: number): string {
	const v = value.trim().toLowerCase();
	if (v === "auto") return "auto";
	if (v === "0") return "0px";
	if (/^-?\d*\.?\d+$/.test(v)) return `${v}px`;
	if (v.endsWith("em") && !v.endsWith("rem")) {
		const n = parseFloat(v);
		return `${Number.isFinite(n) ? n * em : 0}px`;
	}
	return v;
}

function px(value: string): number {
	const n = parseFloat(value);
	return Number.isFinite(n) ? n : 0;
}

function initial(parent: Computed | null): Computed {
	return {
		display: "block",
		position: "relative",
		top: "auto",
		right: "auto",
		bottom: "auto",
		left: "auto",
		width: "auto",
		height: "auto",
		minWidth: "auto",
		minHeight: "auto",
		maxWidth: "auto",
		maxHeight: "auto",
		aspectRatio: 0,
		margin: ["0px", "0px", "0px", "0px"],
		padding: ["0px", "0px", "0px", "0px"],
		borderWidth: [0, 0, 0, 0],
		borderColor: null,
		borderRadius: 0,
		backgroundColor: null,
		backgroundImage: null,
		boxSizing: "content-box",
		overflow: "visible",
		flexDirection: "row",
		flexWrap: "nowrap",
		justifyContent: "flex-start",
		alignItems: "stretch",
		alignSelf: "auto",
		rowGap: "0px",
		columnGap: "0px",
		flexGrow: 0,
		flexShrink: 1,
		flexBasis: "auto",
		color: parent ? parent.color : [1, 1, 1, 1],
		fontSize: parent ? parent.fontSize : 16,
		fontWeight: parent ? parent.fontWeight : 400,
		textAlign: parent ? parent.textAlign : "left",
		lineHeight: 0,
		// `normal` (no declaration) inherits as "normal" (the factor is applied
		// to each element's own font size); an explicit length inherits as px.
		lineHeightPx: parent ? parent.lineHeightPx : 0,
		opacity: 1,
		letterSpacing: 0,
		textOverflow: "clip",
		maxLines: 0,
		whiteSpace: "normal",
		translateX: 0,
		translateY: 0,
		scrollX: 0,
		scrollY: 0,
	};
}

function apply(cs: Computed, prop: string, value: string): void {
	const em = cs.fontSize;
	switch (prop) {
		case "display":
			cs.display = value === "inline-block" ? "block" : value.toLowerCase();
			break;
		case "position":
			cs.position = value.toLowerCase();
			break;
		case "top":
		case "right":
		case "bottom":
		case "left":
			cs[prop] = normLen(value, em);
			break;
		case "width":
		case "height":
		case "min-width":
		case "min-height":
		case "max-width":
		case "max-height":
		case "flex-basis":
			cs[camel(prop) as "width"] = normLen(value, em);
			break;
		case "margin-top":
		case "margin-right":
		case "margin-bottom":
		case "margin-left":
			cs.margin[QUAD.indexOf(prop.slice(7))] = normLen(value, em);
			break;
		case "padding-top":
		case "padding-right":
		case "padding-bottom":
		case "padding-left":
			cs.padding[QUAD.indexOf(prop.slice(8))] = normLen(value, em);
			break;
		case "border-top-width":
		case "border-right-width":
		case "border-bottom-width":
		case "border-left-width":
			cs.borderWidth[QUAD.indexOf(prop.slice(7, prop.length - 6))] = px(normLen(value, em));
			break;
		case "border-color":
			cs.borderColor = parseColor(value);
			break;
		case "border-radius":
			cs.borderRadius = px(normLen(value, em));
			break;
		case "background-color":
			cs.backgroundColor = parseColor(value);
			break;
		case "background-image": {
			const g = parseGradient(value);
			if (g) cs.backgroundImage = g;
			break;
		}
		case "color":
			cs.color = parseColor(value);
			break;
		case "font-size": {
			const v = value.trim().toLowerCase();
			if (v.endsWith("em") && !v.endsWith("rem")) cs.fontSize = em * parseFloat(v);
			else if (v.endsWith("%")) cs.fontSize = (em * parseFloat(v)) / 100;
			else cs.fontSize = px(normLen(v, em));
			break;
		}
		case "font-weight": {
			const v = value.trim().toLowerCase();
			if (v === "normal") cs.fontWeight = 400;
			else if (v === "bold" || v === "bolder") cs.fontWeight = 700;
			else if (v === "lighter") cs.fontWeight = 300;
			else if (Number.isFinite(parseFloat(v))) cs.fontWeight = parseFloat(v);
			break;
		}
		case "text-align":
			cs.textAlign = value.trim().toLowerCase() === "center" ? "center" : value.trim().toLowerCase() === "right" || value.trim().toLowerCase() === "end" ? "right" : "left";
			break;
		case "line-height": {
			const v = value.trim().toLowerCase();
			if (v === "normal") cs.lineHeightPx = 0;
			else if (v.endsWith("%")) cs.lineHeightPx = (em * parseFloat(v)) / 100;
			else if (/^-?\d*\.?\d+$/.test(v)) cs.lineHeightPx = em * parseFloat(v);
			else cs.lineHeightPx = px(normLen(v, em));
			break;
		}
		case "opacity": {
			const n = parseFloat(value);
			cs.opacity = Number.isFinite(n) ? Math.max(0, Math.min(1, n)) : 1;
			break;
		}
		case "overflow":
		case "overflow-x":
		case "overflow-y": {
			const v = value.trim().toLowerCase();
			cs.overflow = v === "visible" ? "visible" : v === "scroll" ? "scroll" : "hidden";
			break;
		}
		case "scroll-x":
			cs.scrollX = px(normLen(value, em));
			break;
		case "scroll-y":
			cs.scrollY = px(normLen(value, em));
			break;
		case "translate-x":
			cs.translateX = px(normLen(value, em));
			break;
		case "translate-y":
			cs.translateY = px(normLen(value, em));
			break;
		case "box-sizing":
			cs.boxSizing = value.trim().toLowerCase() === "border-box" ? "border-box" : "content-box";
			break;
		case "flex-direction":
		case "flex-wrap":
		case "justify-content":
		case "align-items":
		case "align-self":
			cs[camel(prop) as "flexDirection"] = value.trim().toLowerCase();
			break;
		case "row-gap":
			cs.rowGap = normLen(value, em);
			break;
		case "column-gap":
			cs.columnGap = normLen(value, em);
			break;
		case "flex-grow":
			cs.flexGrow = parseFloat(value) || 0;
			break;
		case "flex-shrink": {
			const n = parseFloat(value);
			cs.flexShrink = Number.isFinite(n) ? n : 1;
			break;
		}
		case "aspect-ratio": {
			const m = value.trim().match(/^([\d.]+)(?:\s*\/\s*([\d.]+))?$/);
			if (m) {
				const a = parseFloat(m[1]);
				const b = m[2] ? parseFloat(m[2]) : 1;
				cs.aspectRatio = b > 0 ? a / b : 0;
			}
			break;
		}
		case "letter-spacing": {
			const v = value.trim().toLowerCase();
			cs.letterSpacing = v === "normal" ? 0 : px(normLen(v, em));
			break;
		}
		case "text-overflow":
			cs.textOverflow = value.trim().toLowerCase() === "ellipsis" ? "ellipsis" : "clip";
			break;
		case "white-space":
			cs.whiteSpace = value.trim().toLowerCase() === "nowrap" ? "nowrap" : "normal";
			break;
		case "max-lines": {
			const n = parseInt(value.trim(), 10);
			cs.maxLines = Number.isFinite(n) && n > 0 ? n : 0;
			break;
		}
		case "transform": {
			const v = value.trim();
			if (v === "none") {
				cs.translateX = 0;
				cs.translateY = 0;
				break;
			}
			for (const part of v.split(/\s+/)) {
				const m = part.match(/^translate([XY])\((-?[\d.]+)(?:px)?\)$/);
				if (!m) break;
				if (m[1] === "X") cs.translateX = parseFloat(m[2]);
				else cs.translateY = parseFloat(m[2]);
			}
			break;
		}
		default:
			break;
	}
}

function camel(prop: string): string {
	return prop.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());
}

/** Declarations of an inline `style` string or style object, shorthands expanded. */
function inlineDecls(el: ElLike): Map<string, string> {
	const out = new Map<string, string>();
	const expandAll = (decls: Decl[]) => {
		for (const d of decls) expand(d.prop, d.value, out);
	};
	if (el.inlineStyle) expandAll(parseDecls(el.inlineStyle));
	if (el.styleObj) {
		const decls: Decl[] = [];
		for (const key of Object.keys(el.styleObj)) {
			const value = el.styleObj[key];
			if (value === null || value === undefined || value === false || value === "") continue;
			const prop = key.startsWith("--") ? key : key.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
			decls.push({ prop, value: String(value) });
		}
		expandAll(decls);
	}
	return out;
}

// ---------------------------------------------------------------------------
// computed-style cache
//
// A node's rule-derived style depends only on its own shape (tag, id, classes,
// attrs, position among its siblings) and on its parent's style. The kit
// rebuilds the whole tree whenever its key changes (tab switch, focus move,
// clock tick), and matching every rule for every node on each rebuild costs
// milliseconds in QuickJS — so the rule-derived style is remembered per shape
// chain. Inline styles are applied on top per call (they are what animations
// mutate, so they never enter the cache).
// ---------------------------------------------------------------------------

const styleCache = new Map<string, Computed>();
/** The cache key of each Computed this engine produced (children build on it). */
const keyOf = new WeakMap<Computed, string>();
let cacheGen = 0;
let cachePrefix = "0|";
const CACHE_LIMIT = 4096;

function cacheKey(el: ElLike, parent: Computed | null): string {
	let parentKey = cachePrefix;
	if (parent) {
		const k = keyOf.get(parent);
		if (k === undefined || !k.startsWith(cachePrefix)) return "";
		parentKey = k;
	}
	let idx = -1;
	let count = 0;
	if (el.parent) {
		const kids = el.parent.children;
		for (let i = 0; i < kids.length; i++) {
			const c = kids[i];
			if (c.kind === "text" || c.kind === "comment") continue;
			if (c === el) idx = count;
			count++;
		}
		if (idx < 0) return ""; // not in its parent's list (hand-built): no cache
	}
	let classes = "";
	if (el.classes && el.classes.size > 0) {
		let first = true;
		for (const c of el.classes) {
			classes += first ? c : "." + c;
			first = false;
		}
	}
	let attrs = "";
	if (el.attrs) for (const k in el.attrs) attrs += "[" + k + "=" + el.attrs[k] + "]";
	return parentKey + "/" + el.tag + "#" + ((el.attrs && el.attrs.id) || "") + "." + classes + attrs + "@" + idx + ":" + count;
}

function cloneComputed(cs: Computed): Computed {
	return {
		...cs,
		margin: [cs.margin[0], cs.margin[1], cs.margin[2], cs.margin[3]],
		padding: [cs.padding[0], cs.padding[1], cs.padding[2], cs.padding[3]],
		borderWidth: [cs.borderWidth[0], cs.borderWidth[1], cs.borderWidth[2], cs.borderWidth[3]],
	};
}

/** Apply a declaration set (font-size first: line-height and em resolve against it). */
function applyDecls(cs: Computed, decls: Map<string, string>): void {
	for (const [prop, value] of decls) if (prop === "font-size") apply(cs, prop, value);
	for (const [prop, value] of decls) if (prop !== "font-size" && prop !== "line-height") apply(cs, prop, value);
	for (const [prop, value] of decls) if (prop === "line-height") apply(cs, prop, value);
	cs.lineHeight = cs.lineHeightPx > 0 ? cs.lineHeightPx : cs.fontSize * 1.3;
}

/** Computed style of `el`, given its parent's. */
export function computeStyle(el: ElLike, parent: Computed | null): Computed {
	const key = cacheKey(el, parent);
	const inline = el.inlineStyle || el.styleObj ? inlineDecls(el) : null;
	const hasInline = inline !== null && inline.size > 0;
	const hit = key !== "" ? styleCache.get(key) : undefined;
	if (hit) {
		if (!hasInline) return hit;
		// Inline styles differ per node instance (animated style objects):
		// work on a copy, the cached style stays rule-only.
		const copy = cloneComputed(hit);
		keyOf.set(copy, key);
		if (inline) applyDecls(copy, inline);
		return copy;
	}
	const cs = initial(parent);
	const matched: { rule: Rule; spec: [number, number, number] }[] = [];
	for (const rule of rules) {
		for (const sel of rule.selectors) {
			if (matchComplex(sel, el)) {
				matched.push({ rule, spec: specificity(sel) });
				break;
			}
		}
	}
	matched.sort((x, y) => cmpSpec(x.spec, y.spec) || x.rule.order - y.rule.order);
	const decls = new Map<string, string>();
	for (const m of matched) for (const d of m.rule.decls) expand(d.prop, d.value, decls);
	if (hasInline && inline) for (const [prop, value] of inline) decls.set(prop, value);
	applyDecls(cs, decls);
	if (key !== "") {
		if (styleCache.size >= CACHE_LIMIT) styleCache.clear();
		styleCache.set(key, cs);
		keyOf.set(cs, key);
	}
	return cs;
}

/** How many rules are registered (0 = no stylesheet: the kit skips the cascade). */
export function cssRuleCount(): number {
	return rules.length;
}

/** Only the tests need this: forget every registered rule. */
export function resetCss(): void {
	rules.length = 0;
	nextOrder = 0;
	styleCache.clear();
	cacheGen++;
	cachePrefix = cacheGen + "|";
}
