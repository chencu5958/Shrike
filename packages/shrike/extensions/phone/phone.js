"use strict";
(() => {
  // ../../packages/shrike/sdk/ui.ts
  var Fragment = "#fragment";
  function h(type, props, ...kids) {
    const p = props || {};
    const kidsList = kids.length ? kids : p.children !== void 0 ? [p.children] : [];
    const children = flatten(kidsList);
    if (typeof type === "function") {
      const out = type({ ...p, children });
      return out === void 0 || out === null ? { tag: "div", style: {}, children: [] } : out;
    }
    return { tag: type === Fragment ? Fragment : String(type), style: p.style || {}, children };
  }
  function flatten(items) {
    const out = [];
    const walk = (c) => {
      if (c === null || c === void 0 || typeof c === "boolean") return;
      if (Array.isArray(c)) {
        for (const x of c) walk(x);
        return;
      }
      out.push(c);
    };
    for (const c of items) walk(c);
    return out;
  }
  var NAMED = {
    transparent: [0, 0, 0, 0],
    white: [1, 1, 1, 1],
    black: [0, 0, 0, 1],
    red: [1, 0, 0, 1],
    green: [0, 0.6, 0.2, 1],
    blue: [0.2, 0.4, 1, 1],
    gray: [0.5, 0.5, 0.5, 1],
    grey: [0.5, 0.5, 0.5, 1],
    orange: [1, 0.6, 0.1, 1],
    yellow: [1, 0.9, 0.2, 1]
  };
  var colorCache = /* @__PURE__ */ new Map();
  function parseColor(input) {
    const key = input.trim().toLowerCase();
    const hit = colorCache.get(key);
    if (hit) return hit;
    let out = [1, 1, 1, 1];
    const hex = (s) => parseInt(s, 16) / 255;
    if (NAMED[key]) {
      out = NAMED[key];
    } else if (key.startsWith("#")) {
      const h2 = key.slice(1);
      if (h2.length === 3) out = [hex(h2[0] + h2[0]), hex(h2[1] + h2[1]), hex(h2[2] + h2[2]), 1];
      else if (h2.length === 6) out = [hex(h2.slice(0, 2)), hex(h2.slice(2, 4)), hex(h2.slice(4, 6)), 1];
      else if (h2.length === 8) out = [hex(h2.slice(0, 2)), hex(h2.slice(2, 4)), hex(h2.slice(4, 6)), hex(h2.slice(6, 8))];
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
  function splitTop(text) {
    const out = [];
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
  function parseGradient(input) {
    const m = input.trim().match(/^linear-gradient\(([\s\S]+)\)$/);
    if (!m) return null;
    const parts = splitTop(m[1]);
    if (parts.length < 3) return null;
    const head = parts[0].toLowerCase();
    const dir = head === "180deg" || head === "to bottom" ? 1 : 0;
    return { from: parseColor(parts[1]), to: parseColor(parts[2]), dir };
  }
  function px(v, base) {
    if (v === void 0) return 0;
    if (typeof v === "number") return v;
    const t = v.trim();
    if (t.endsWith("%")) return base * parseFloat(t) / 100;
    return parseFloat(t) || 0;
  }
  function padOf(s) {
    const p = px(s.padding, 0);
    let [t, r, b, l] = [p, p, p, p];
    if (s.paddingX !== void 0) l = r = px(s.paddingX, 0);
    if (s.paddingY !== void 0) t = b = px(s.paddingY, 0);
    if (s.paddingTop !== void 0) t = px(s.paddingTop, 0);
    if (s.paddingRight !== void 0) r = px(s.paddingRight, 0);
    if (s.paddingBottom !== void 0) b = px(s.paddingBottom, 0);
    if (s.paddingLeft !== void 0) l = px(s.paddingLeft, 0);
    return [t, r, b, l];
  }
  function marOf(s) {
    const m = px(s.margin, 0);
    let [t, r, b, l] = [m, m, m, m];
    if (s.marginX !== void 0) l = r = px(s.marginX, 0);
    if (s.marginY !== void 0) t = b = px(s.marginY, 0);
    if (s.marginTop !== void 0) t = px(s.marginTop, 0);
    if (s.marginRight !== void 0) r = px(s.marginRight, 0);
    if (s.marginBottom !== void 0) b = px(s.marginBottom, 0);
    if (s.marginLeft !== void 0) l = px(s.marginLeft, 0);
    return [t, r, b, l];
  }
  var BASE_TEXT = {
    color: [1, 1, 1, 1],
    fontSize: 16,
    fontWeight: 400,
    textAlign: "left",
    lineHeight: 1.3
  };
  function makeNode(style, opacity, inh) {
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
      lineH: 0
    };
  }
  function buildChild(c, opacity, inh) {
    if (typeof c === "string" || typeof c === "number") {
      const node2 = makeNode({}, opacity, inh);
      node2.text = String(c);
      return [node2];
    }
    if (Array.isArray(c)) return c.flatMap((k) => buildChild(k, opacity, inh));
    if (c === null || c === void 0 || typeof c === "boolean") return [];
    const v = c;
    if (v.tag === Fragment) return v.children.flatMap((k) => buildChild(k, opacity, inh));
    const s = v.style || {};
    const op = opacity * (s.opacity === void 0 ? 1 : s.opacity);
    const own = {
      color: s.color ? parseColor(s.color) : inh.color,
      fontSize: s.fontSize === void 0 ? inh.fontSize : s.fontSize,
      fontWeight: s.fontWeight === void 0 ? inh.fontWeight : s.fontWeight,
      textAlign: s.textAlign === void 0 ? inh.textAlign : s.textAlign,
      lineHeight: s.lineHeight === void 0 ? inh.lineHeight : s.lineHeight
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
  function weightOf(weight) {
    return weight >= 600 ? 2 : weight >= 500 ? 1 : 0;
  }
  function len(v) {
    if (v === void 0) return void 0;
    if (typeof v === "number") return v;
    const t = v.trim();
    if (t.endsWith("%")) return t;
    return parseFloat(t) || 0;
  }
  function layoutStyle(node) {
    const s = node.style;
    const flex = s.display === "flex";
    const dir = s.flexDirection ?? "row";
    const style = {
      display: flex ? "flex" : "block",
      // The kit's width includes padding (CSS border-box).
      boxSizing: "border-box",
      position: s.position === "absolute" ? "absolute" : "relative",
      flexDirection: dir,
      flexGrow: s.flexGrow ?? 0,
      margin: node.mar,
      padding: node.pad
    };
    if (flex) {
      style.justifyContent = s.justifyContent ?? "flex-start";
      style.alignItems = s.alignItems ?? (dir === "row" ? "flex-start" : "stretch");
    }
    if (s.gap !== void 0) {
      style.rowGap = s.gap;
      style.columnGap = s.gap;
    }
    if (s.top !== void 0) style.top = len(s.top);
    if (s.right !== void 0) style.right = len(s.right);
    if (s.bottom !== void 0) style.bottom = len(s.bottom);
    if (s.left !== void 0) style.left = len(s.left);
    if (s.width !== void 0) style.width = len(s.width);
    if (s.minWidth !== void 0) style.minWidth = len(s.minWidth);
    if (s.maxWidth !== void 0) style.maxWidth = len(s.maxWidth);
    if (s.height !== void 0) style.height = len(s.height);
    if (s.minHeight !== void 0) style.minHeight = len(s.minHeight);
    if (s.maxHeight !== void 0) style.maxHeight = len(s.maxHeight);
    if (s.overflow === "hidden") style.overflow = "hidden";
    return style;
  }
  var lastRequest = "";
  var lastResult = null;
  function layout(root, w, h2) {
    const nodes = [];
    const collect = (n) => {
      if (n.style.display === "none") return;
      nodes.push(n);
      if (n.text !== "") return;
      for (const k of n.children) collect(k);
    };
    collect(root);
    const index = /* @__PURE__ */ new Map();
    nodes.forEach((n, i) => index.set(n, i));
    const req = [];
    for (const n of nodes) {
      if (n.text !== "") {
        n.lineH = n.fontSize * n.lineHeight;
        req.push({ s: {}, t: n.text, fs: n.fontSize, fw: weightOf(n.fontWeight), lh: n.lineH });
      } else {
        const kids = [];
        for (const k of n.children) {
          const i = index.get(k);
          if (i !== void 0) kids.push(i);
        }
        req.push({ s: layoutStyle(n), c: kids });
      }
    }
    const request = JSON.stringify({ w, h: h2, n: req });
    let result;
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
  function place(node, ox, oy) {
    node.x += ox;
    node.y += oy;
    for (const k of node.children) place(k, ox, oy);
  }
  function emit(node) {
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
        gradient.dir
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
  function render(child, x, y, w, h2) {
    const root = makeNode({ width: w, height: h2 }, 1, BASE_TEXT);
    root.children.push(...buildChild(child, 1, BASE_TEXT));
    layout(root, w, h2);
    place(root, x, y);
    emit(root);
  }

  // ../../packages/shrike/extensions/phone/src/entry.tsx
  shrike.log("phone app extension loaded (TypeScript)");
  function Pill(props) {
    return /* @__PURE__ */ h("div", { style: { paddingX: 16, paddingY: 6, borderRadius: 999, backgroundColor: props.color } }, /* @__PURE__ */ h("div", { style: { fontSize: 26, fontWeight: 600, color: "#0a0d12" } }, props.text));
  }
  function App(props) {
    return /* @__PURE__ */ h("div", { style: { width: "100%", height: props.h, backgroundColor: "#0a0d12", padding: 48 } }, /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 52, fontWeight: 700, color: "#ffffff" } }, "Shrike Core (TS)"), /* @__PURE__ */ h(Pill, { text: "0.1.0", color: "#ffb840" })), /* @__PURE__ */ h("div", { style: { height: 3, backgroundColor: "#404c66", marginTop: 32, marginBottom: 44 } }), /* @__PURE__ */ h("div", { style: { fontSize: 40, fontWeight: 600, color: "#d9e6ff" } }, "Hello World"), /* @__PURE__ */ h("div", { style: { fontSize: 30, color: "#99a6bf", marginTop: 20 } }, "Test app \xB7 Core 0.1.0"), /* @__PURE__ */ h("div", { style: { fontSize: 26, color: "#808ca6", marginTop: 40 } }, "A TSX screen laid out by the Shrike UI kit, drawn on the phone display."));
  }
  shrike.phone.app("shrike_core", "Shrike Core (TS)", (w, height, _taps, opened) => {
    if (opened) shrike.toast("Test toast from the phone app", "info");
    render(/* @__PURE__ */ h(App, { w, h: height }), 0, 0, w, height);
  });
})();
