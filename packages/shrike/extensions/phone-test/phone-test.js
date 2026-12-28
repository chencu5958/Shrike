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
    const gradient2 = s.background ? parseGradient(s.background) : null;
    if (gradient2) {
      shrike.ui.gradient(
        node.x,
        node.y,
        node.w,
        node.h,
        gradient2.from[0],
        gradient2.from[1],
        gradient2.from[2],
        gradient2.from[3] * o,
        gradient2.to[0],
        gradient2.to[1],
        gradient2.to[2],
        gradient2.to[3] * o,
        gradient2.dir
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
        const line2 = node.lines[i];
        if (!line2) continue;
        shrike.ui.text(x, node.y + node.pad[0] + i * node.lineH, line2, node.fontSize, c[0], c[1], c[2], c[3] * o, align, weight);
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

  // ../../packages/shrike/extensions/phone-test/src/entry.tsx
  var ID = "phone-test";
  var LABEL = "Phone Test (TS)";
  var COST_RECT = 1;
  var COST_ROUND = 6;
  var COST_OUTLINE = 4;
  var COST_LINE = 1;
  var COST_GRADIENT = 1;
  var SPRITE_BUDGET = 360;
  shrike.log("phone test extension loaded (TypeScript)");
  function Pill(props) {
    return /* @__PURE__ */ h("div", { style: { paddingX: 16, paddingY: 6, borderRadius: 999, backgroundColor: props.color } }, /* @__PURE__ */ h("div", { style: { fontSize: 26, fontWeight: 600, color: "#0a0d12" } }, props.text));
  }
  function Dot(props) {
    return /* @__PURE__ */ h(
      "div",
      {
        style: {
          width: 14,
          height: 14,
          borderRadius: 999,
          backgroundColor: props.color,
          opacity: props.opacity ?? 1
        }
      }
    );
  }
  function Stat(props) {
    return /* @__PURE__ */ h(
      "div",
      {
        style: {
          flexGrow: 1,
          backgroundColor: "#121a2b",
          borderRadius: 18,
          padding: 18,
          borderWidth: 1,
          borderColor: "#243149"
        }
      },
      /* @__PURE__ */ h("div", { style: { fontSize: 20, color: "#7f8da8" } }, props.label),
      /* @__PURE__ */ h("div", { style: { fontSize: 32, fontWeight: 700, color: props.accent ?? "#e8f0ff", marginTop: 6 } }, props.value)
    );
  }
  function InfoRow(props) {
    return /* @__PURE__ */ h(
      "div",
      {
        style: {
          display: "flex",
          flexDirection: "row",
          justifyContent: "space-between",
          alignItems: "center",
          paddingY: 11
        }
      },
      /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", alignItems: "center", gap: 14 } }, /* @__PURE__ */ h(Dot, { color: props.color }), /* @__PURE__ */ h("div", { style: { fontSize: 26, color: "#9fb0cc" } }, props.label)),
      /* @__PURE__ */ h("div", { style: { fontSize: 26, fontWeight: 600, color: "#e8f0ff" } }, props.value)
    );
  }
  function Progress(props) {
    const bh = props.height ?? 10;
    const pct = Math.round(Math.max(0, Math.min(1, props.value)) * 100);
    return /* @__PURE__ */ h("div", { style: { height: bh, backgroundColor: "#0a1020", borderRadius: 999, marginTop: 14, overflow: "hidden" } }, /* @__PURE__ */ h("div", { style: { width: pct + "%", height: bh, borderRadius: 999, backgroundColor: props.color } }));
  }
  function Home(props) {
    const pulse = 0.35 + 0.65 * (0.5 + 0.5 * Math.sin(props.t * 3));
    const bar = 0.5 + 0.5 * Math.sin(props.t * 1.3);
    return /* @__PURE__ */ h(
      "div",
      {
        style: {
          width: "100%",
          height: props.h,
          background: "linear-gradient(180deg, #0b1226, #04060c)",
          padding: 40
        }
      },
      /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 58, fontWeight: 700, color: "#ffffff" } }, "Phone Test"), /* @__PURE__ */ h(Pill, { text: "TS", color: "#ffb840" })),
      /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", alignItems: "center", gap: 12, marginTop: 16 } }, /* @__PURE__ */ h(Dot, { color: "#38e8a0", opacity: pulse }), /* @__PURE__ */ h("div", { style: { fontSize: 26, color: "#8fa3c4" } }, "live on the 3D phone glass")),
      /* @__PURE__ */ h(
        "div",
        {
          style: {
            marginTop: 32,
            borderRadius: 26,
            padding: 30,
            background: "linear-gradient(180deg, #1a2748, #0e1730)",
            borderWidth: 2,
            borderColor: "#2f4270"
          }
        },
        /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 44, fontWeight: 700, color: "#ffffff" } }, "Shrike Core"), /* @__PURE__ */ h(Pill, { text: "0.1.0", color: "#7cc4ff" })),
        /* @__PURE__ */ h("div", { style: { fontSize: 24, color: "#9fb0cc", marginTop: 10 } }, "QuickJS + TSX \u2192 CPU raster \u2192 one sprite"),
        /* @__PURE__ */ h(
          "div",
          {
            style: {
              height: 10,
              backgroundColor: "#0a1020",
              borderRadius: 999,
              marginTop: 24,
              overflow: "hidden"
            }
          },
          /* @__PURE__ */ h(
            "div",
            {
              style: {
                width: Math.round(bar * 100) + "%",
                height: 10,
                borderRadius: 999,
                background: "linear-gradient(90deg, #38e8a0, #7cc4ff)"
              }
            }
          )
        ),
        /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", gap: 14, marginTop: 26 } }, /* @__PURE__ */ h(Stat, { label: "Display", value: props.w + "\xD7" + props.h }), /* @__PURE__ */ h(Stat, { label: "Frame", value: String(props.frame) }), /* @__PURE__ */ h(Stat, { label: "Taps", value: String(props.taps), accent: "#ffb840" }))
      ),
      /* @__PURE__ */ h(
        "div",
        {
          style: {
            marginTop: 26,
            borderRadius: 22,
            backgroundColor: "#0e1526",
            borderWidth: 1,
            borderColor: "#1f2c44",
            padding: 24
          }
        },
        /* @__PURE__ */ h("div", { style: { fontSize: 22, fontWeight: 600, color: "#6f7f9c" } }, "SYSTEM"),
        /* @__PURE__ */ h(InfoRow, { label: "Renderer", value: "CPU raster", color: "#38e8a0" }),
        /* @__PURE__ */ h(InfoRow, { label: "Sprite cost", value: "1 / frame", color: "#7cc4ff" }),
        /* @__PURE__ */ h(InfoRow, { label: "Sprite budget", value: "360 / 400", color: "#ffb840" }),
        /* @__PURE__ */ h(InfoRow, { label: "Layout", value: "TSX kit", color: "#c78bff" })
      ),
      /* @__PURE__ */ h("div", { style: { marginTop: 26, fontSize: 24, color: "#5f6b7d" } }, "Tap the tile on the phone home to switch page. Put the phone away to close.")
    );
  }
  function Showcase(props) {
    const eq = [];
    for (let i = 0; i < 14; i++) {
      const hh = 26 + 84 * Math.abs(Math.sin(props.t * (2.1 + i * 0.17) + i * 0.55));
      const r = Math.round(120 + 100 * Math.sin(props.t + i * 0.4));
      const g = Math.round(190 + 50 * Math.sin(props.t * 1.3 + i * 0.3));
      eq.push({ h: Math.round(hh), c: "rgb(" + r + ", " + g + ", 255)" });
    }
    const m1 = 0.5 + 0.5 * Math.sin(props.t * 1.1);
    const m2 = 0.5 + 0.5 * Math.sin(props.t * 0.8 + 1.7);
    const m3 = 0.5 + 0.5 * Math.sin(props.t * 1.5 + 3.1);
    return /* @__PURE__ */ h(
      "div",
      {
        style: {
          width: "100%",
          height: props.h,
          background: "linear-gradient(180deg, #0c0f1e, #05070f)",
          padding: 40
        }
      },
      /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 58, fontWeight: 700, color: "#ffffff" } }, "UI Kit"), /* @__PURE__ */ h(Pill, { text: "TSX", color: "#c78bff" })),
      /* @__PURE__ */ h("div", { style: { fontSize: 26, color: "#8fa3c4", marginTop: 12 } }, "Declarative tree \u2192 layout \u2192 DrawCmd \u2192 one picture"),
      /* @__PURE__ */ h(
        "div",
        {
          style: {
            marginTop: 30,
            borderRadius: 24,
            padding: 26,
            backgroundColor: "#0e1526",
            borderWidth: 1,
            borderColor: "#22314d"
          }
        },
        /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 30, fontWeight: 600, color: "#d9e6ff" } }, "Telemetry"), /* @__PURE__ */ h(Pill, { text: "LIVE", color: "#38e8a0" })),
        /* @__PURE__ */ h("div", { style: { fontSize: 22, color: "#7f8da8", marginTop: 18 } }, "QuietJS heap"),
        /* @__PURE__ */ h(Progress, { value: 0.25 + 0.6 * m1, color: "#38e8a0" }),
        /* @__PURE__ */ h("div", { style: { fontSize: 22, color: "#7f8da8", marginTop: 16 } }, "Raster budget"),
        /* @__PURE__ */ h(Progress, { value: 0.2 + 0.55 * m2, color: "#7cc4ff" }),
        /* @__PURE__ */ h("div", { style: { fontSize: 22, color: "#7f8da8", marginTop: 16 } }, "Phone link"),
        /* @__PURE__ */ h(Progress, { value: 0.35 + 0.6 * m3, color: "#ffb840" })
      ),
      /* @__PURE__ */ h(
        "div",
        {
          style: {
            marginTop: 26,
            borderRadius: 24,
            padding: 26,
            background: "linear-gradient(180deg, #1a2748, #0e1730)",
            borderWidth: 1,
            borderColor: "#2f4270"
          }
        },
        /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" } }, /* @__PURE__ */ h("div", { style: { fontSize: 30, fontWeight: 600, color: "#d9e6ff" } }, "Equalizer"), /* @__PURE__ */ h("div", { style: { fontSize: 22, color: "#7cc4ff" } }, "frame ", props.frame)),
        /* @__PURE__ */ h("div", { style: { display: "flex", flexDirection: "row", alignItems: "flex-end", gap: 8, marginTop: 22 } }, eq.map((b) => /* @__PURE__ */ h("div", { style: { width: 24, height: b.h, borderRadius: 8, backgroundColor: b.c } })))
      ),
      /* @__PURE__ */ h(
        "div",
        {
          style: {
            marginTop: 26,
            borderRadius: 22,
            backgroundColor: "#0e1526",
            borderWidth: 1,
            borderColor: "#1f2c44",
            padding: 24
          }
        },
        /* @__PURE__ */ h("div", { style: { fontSize: 22, fontWeight: 600, color: "#6f7f9c" } }, "PIPELINE"),
        /* @__PURE__ */ h(InfoRow, { label: "Source", value: "TSX / TS", color: "#7cc4ff" }),
        /* @__PURE__ */ h(InfoRow, { label: "Runtime", value: "QuickJS", color: "#38e8a0" }),
        /* @__PURE__ */ h(InfoRow, { label: "Layout", value: "flex / grid", color: "#c78bff" }),
        /* @__PURE__ */ h(InfoRow, { label: "Output", value: "1 sprite", color: "#ffb840" })
      )
    );
  }
  var sprites = 0;
  var ops = 0;
  function hsl(h2, s, l) {
    const a = s * Math.min(l, 1 - l);
    const f = (n) => {
      const k = ((n + h2 * 12) % 12 + 12) % 12;
      return l - a * Math.max(-1, Math.min(k - 3, Math.min(9 - k, 1)));
    };
    return [f(0), f(8), f(4)];
  }
  function glyphs(text) {
    return text.replace(/ /g, "").length;
  }
  function rnd(i, salt) {
    let x = i * 374761393 + salt * 668265263 | 0;
    x = (x ^ x >>> 13) * 1274126177;
    x = x ^ x >>> 16;
    return (x >>> 0) % 1e5 / 1e5;
  }
  function rect(x, y, w, h2, c, rad = 0, a = 1) {
    shrike.ui.rect(x, y, w, h2, c[0], c[1], c[2], a, rad);
    sprites += rad >= 1 ? COST_ROUND : COST_RECT;
    ops += 1;
  }
  function outline(x, y, w, h2, c, rad, t, a = 1) {
    shrike.ui.rectOutline(x, y, w, h2, c[0], c[1], c[2], a, rad, t);
    sprites += COST_OUTLINE;
    ops += 1;
  }
  function line(x1, y1, x2, y2, c, t, a = 1) {
    shrike.ui.line(x1, y1, x2, y2, c[0], c[1], c[2], a, t);
    sprites += COST_LINE;
    ops += 1;
  }
  function gradient(x, y, w, h2, c0, c1, dir, a0 = 1, a1 = 1) {
    shrike.ui.gradient(x, y, w, h2, c0[0], c0[1], c0[2], a0, c1[0], c1[1], c1[2], a1, dir);
    sprites += COST_GRADIENT;
    ops += 1;
  }
  function label(x, y, text, size, c, align = 0, weight = 0, a = 1) {
    shrike.ui.text(x, y, text, size, c[0], c[1], c[2], a, align, weight);
    sprites += glyphs(text);
    ops += 1;
  }
  var TITLE = "SPRITE STRESS";
  var PILL = "TS";
  var STARS = 70;
  var PARTICLES = 160;
  var SQUARES = 40;
  var RAYS = 36;
  var BARS = 24;
  var RINGS = 5;
  var HUD_OPS = 7;
  function drawStress(w, h2, t) {
    sprites = 0;
    ops = 0;
    const cx = w / 2;
    const cy = 690;
    rect(0, 0, w, h2, [0.035, 0.045, 0.09]);
    for (let i = 0; i < STARS; i++) {
      const sx = rnd(i, 1) * w;
      const sy2 = rnd(i, 2) * h2;
      const tw = 0.25 + 0.75 * (0.5 + 0.5 * Math.sin(t * (1.2 + rnd(i, 3) * 2) + rnd(i, 4) * 6.28));
      const s = 2 + rnd(i, 5) * 3;
      rect(sx, sy2, s, s, [0.72, 0.82, 1], 0, tw);
    }
    for (let i = 1; i < 8; i++) line(i * w / 8, 0, i * w / 8, h2, [0.35, 0.45, 0.8], 1, 0.07);
    for (let i = 1; i < 7; i++) line(0, i * h2 / 7, w, i * h2 / 7, [0.35, 0.45, 0.8], 1, 0.07);
    for (let i = 0; i < RINGS; i++) {
      const ph = (t * 0.45 + i / RINGS) % 1;
      const r = 90 + ph * 430;
      const a = 0.14 + 0.5 * (1 - ph);
      outline(cx - r, cy - r * 0.82, r * 2, r * 1.64, hsl(0.54 + i * 0.04, 0.8, 0.62), 999, 3, a);
    }
    for (let i = 0; i < 5; i++) {
      const a = t * 1.4 - i * 0.085;
      line(cx, cy, cx + Math.cos(a) * 360, cy + Math.sin(a) * 360 * 0.82, [0.35, 1, 0.8], 2, 0.55 - i * 0.11);
    }
    for (let i = 3; i >= 1; i--) {
      const s = 42 + i * 26 + 6 * Math.sin(t * 3 + i);
      rect(cx - s / 2, cy - s / 2, s, s, [0.4 + 0.18 * i, 0.9, 0.82], 999, 0.12 + 0.06 * (4 - i));
    }
    for (let i = 0; i < BARS; i++) {
      const bh = 24 + 70 * Math.abs(Math.sin(t * 2.2 + i * 0.45));
      gradient(
        24 + i * 27,
        h2 - 24 - bh,
        22,
        bh,
        hsl(i / BARS + t * 0.05, 0.9, 0.6),
        hsl(i / BARS + 0.12 + t * 0.05, 0.9, 0.35),
        1
      );
    }
    for (let i = 0; i < RAYS; i++) {
      const a = t * 0.35 + i * Math.PI * 2 / RAYS;
      const r0 = 120 + 30 * Math.sin(t * 1.7 + i);
      const r1 = r0 + 160 + 60 * Math.sin(t * 1.3 + i * 0.7);
      line(
        cx + Math.cos(a) * r0,
        cy + Math.sin(a) * r0,
        cx + Math.cos(a) * r1,
        cy + Math.sin(a) * r1,
        hsl(0.55 + 0.1 * Math.sin(t + i), 0.7, 0.62),
        3
      );
    }
    for (let i = 0; i < SQUARES; i++) {
      const a = -t * 0.25 + i * Math.PI * 2 / SQUARES;
      const s = 26 + 20 * (0.5 + 0.5 * Math.sin(t * 1.5 + i * 0.9));
      outline(
        cx + Math.cos(a) * 300 - s / 2,
        cy + Math.sin(a) * 300 * 0.82 - s / 2,
        s,
        s,
        hsl(i / SQUARES - t * 0.08, 0.8, 0.6),
        8,
        3
      );
    }
    for (let i = 0; i < PARTICLES; i++) {
      const lane = i % 40;
      const r = 110 + lane * 5.6;
      const speed = (0.5 + i % 7 * 0.16) * (lane % 2 ? 1 : -1);
      const a = t * speed + i * 2.39996;
      const s = 10 + i % 5 * 3 + 3 * Math.sin(t * 3 + i);
      rect(
        cx + Math.cos(a) * r - s / 2,
        cy + Math.sin(a) * r * 0.82 - s / 2,
        s,
        s,
        hsl(i / PARTICLES + t * 0.1, 0.9, 0.55),
        s / 2
      );
    }
    const m = 22;
    const len2 = 64;
    const bc = [0.45, 0.85, 1];
    line(m, m, m + len2, m, bc, 4);
    line(m, m, m, m + len2, bc, 4);
    line(w - m, m, w - m - len2, m, bc, 4);
    line(w - m, m, w - m, m + len2, bc, 4);
    line(m, h2 - m, m + len2, h2 - m, bc, 4);
    line(m, h2 - m, m, h2 - m - len2, bc, 4);
    line(w - m, h2 - m, w - m - len2, h2 - m, bc, 4);
    line(w - m, h2 - m, w - m, h2 - m - len2, bc, 4);
    const sy = t * 140 % (h2 + 120) - 60;
    gradient(0, sy, w, 60, [0.45, 0.85, 1], [0.45, 0.85, 1], 1, 0, 0.1);
    const scene = sprites;
    const sceneOps = ops;
    let total = scene;
    let l1 = "";
    let l2 = "";
    let l3 = "";
    for (let k = 0; k < 6; k++) {
      l1 = "SPRITES " + total + " / " + SPRITE_BUDGET;
      l2 = "1 SPRITE DRAWN \xB7 " + (sceneOps + HUD_OPS) + " OPS";
      l3 = "ATLAS PATH WOULD DROP " + Math.max(0, total - SPRITE_BUDGET);
      total = scene + glyphs(TITLE) + glyphs(PILL) + glyphs(l1) + glyphs(l2) + glyphs(l3) + COST_ROUND + COST_RECT;
    }
    label(24, 22, TITLE, 40, [1, 1, 1], 0, 2);
    rect(w - 24 - 62, 24, 62, 40, [1, 0.72, 0.25], 999);
    label(w - 24 - 31, 30, PILL, 24, [0.04, 0.05, 0.07], 1, 2);
    rect(24, 84, w - 48, 2, [0.25, 0.3, 0.4]);
    label(24, 96, l1, 30, [1, 0.72, 0.25], 0, 2);
    label(24, 136, l2, 20, [0.65, 0.72, 0.85]);
    label(24, 162, l3, 20, [0.55, 0.6, 0.72]);
    return { sprites: total, ops: sceneOps + HUD_OPS };
  }
  var page = 0;
  var frames = 0;
  var PAGES = ["sprite stress", "home", "showcase"];
  shrike.phone.app(ID, LABEL, (w, height, taps, opened) => {
    if (opened) {
      page = 0;
      frames = 0;
      shrike.log("phone test: open on the " + w + "x" + height + " display (" + PAGES[page] + ")");
    } else if (taps > 0) {
      page = (page + taps) % PAGES.length;
      shrike.log("phone test: page " + PAGES[page]);
    }
    frames += 1;
    const t = shrike.now() / 1e6;
    if (page === 0) {
      const drawn = drawStress(w, height, t);
      if (frames % 30 === 1) {
        shrike.log(
          "phone test: sprite stress: " + drawn.sprites + " sprites in the atlas path (budget " + SPRITE_BUDGET + "), " + drawn.ops + " ops, 1 sprite drawn"
        );
        shrike.debug.metric("phone-test", "atlas sprites", drawn.sprites, "sprites");
        shrike.debug.metric("phone-test", "raster ops", drawn.ops, "ops");
      }
    } else if (page === 2) {
      render(/* @__PURE__ */ h(Showcase, { w, h: height, frame: frames, t }), 0, 0, w, height);
    } else {
      render(/* @__PURE__ */ h(Home, { w, h: height, taps, frame: frames, t }), 0, 0, w, height);
    }
  });
})();
