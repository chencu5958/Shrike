/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike 911 - the Shrike emergency-response app on the phone display
// (690 x 1206), TSX + the Kestrel UI Engine UI kit.
//
// Source layout:
//   theme/         app.css (the stylesheet, registered with the kit's CSS
//                  engine by css.ts) + metrics and the run-time colours
//   util/          pad2()
//   model/         types, static data (services, settings), mock + core
//   app/           state, the clock tick, actions, focus / keys
//   audio/         the phone sounds (assets/audio)
//   ui/            backdrop, chrome, unit rows, About sheet, tweens, the
//                  glow-driven live styles, the three tab pages
//   lang/ + i18n   the dictionaries and their entry
//   entry.tsx      the root view and the registration (this file)
//
// Three tabs (ported from the design prototype):
//   响应  response scenes: the current scene (tier blocks, chips), its units
//         with ETA bars, and the dispatch buttons (self / map waypoint)
//   呼叫  the 911 call: dial -> ringing -> service picker -> sent (unit on the way)
//   设置  grouped switches (出警 / 单位行为 / 自动化 / 实验性), About sheet, reset
//
// The dispatch core is the SRK module `shrike.srk["shrike-911"]`
// (`modules/shrike-911/`): the response scenes, units, ETA countdowns, the
// call state machine and the switch set live in that native module, written
// from scratch for Shrike-NextGen. Without the module (browser preview, dev,
// a package that does not ship it) the app runs the same model as a mock
// (`model/mock.ts`). The switches are saved with `shrike.storage.plain` (a
// readable JSON file per extension) and handed to the core on start. Every
// action confirms itself with a toast (shrike.toast) and the call state is
// published on the app bus as `shrike.911.call` (readable from VISE:
// `shrike.*` is on the whitelist).
//
// The app ships official Chinese, English and Spanish strings (`i18n.ts`):
// the game's language (`shrike.game.language()`) picks the dictionary,
// Chinese for any "zh*" tag, Spanish for "es*", English otherwise.
//
// Keys (the app takes the phone's navigation keys; Backspace is bound to
// "back"): up / down move the focus, accept activates the focused row,
// left / right switch tab (on the scene switcher of 响应: change scene),
// Backspace closes the sheet, ends the call or leaves the app.
import { h, render, ScrollBox } from "@shrike/ui";
import { lang, refreshLang } from "./i18n";
import { HINT_H, STATUS_H, TABS_H } from "./theme";
import "./theme/css";
import { clockText, publishCall, state, tick } from "./app/state";
import { focusedId, onKey, switchTab } from "./app/focus";
import { anim, focusGlow, snapKey, viewEnter } from "./ui/anim";
import { applyGlow } from "./ui/live";
import { AboutSheet } from "./ui/about";
import { drawBackground, resetBackground } from "./ui/background";
import { StatusBar, TabBar } from "./ui/chrome";
import type { Page } from "./ui/block";
import { buildPage, hintText } from "./ui/pages";

const ID = "shrike-911";
const LABEL = "Shrike 911";

shrike.log("shrike 911 extension loaded (TypeScript)");
shrike.log("shrike 911: language " + lang() + " (game " + shrike.game.language() + ")");

// The core is advanced once per second (ETAs, fleeing suspects).
shrike.onTick(tick);

function App(props: { w: number; height: number; page: Page }) {
	const contentH = props.height - STATUS_H - HINT_H - TABS_H;
	return (
		<div class="app" style={{ height: props.height }}>
			<div class="app-top" />
			<StatusBar />
			<ScrollBox height={contentH} scrollY={props.page.scroll}>
				<div
					class="page"
					style={
						// The page is one absolutely positioned block: its width
						// resolves to the whole display (an in-flow child would
						// wrap the unit chips and badges). New views slide in
						// from the side they came from and fade in: the draw
						// callback sets `translateX` / `opacity` on this object
						// each frame (the kit picks the change up without a
						// rebuild).
						(anim.page = { height: props.page.total })
					}
				>
					{props.page.blocks.map((b) => (
						<div style={{ height: b.h }}>{b.node}</div>
					))}
				</div>
			</ScrollBox>
			<div class="hint" style={{ height: HINT_H }}>
				<div class="hint-text">{hintText()}</div>
			</div>
			<TabBar tab={state.tab} w={props.w} />
			{state.sheet === "about" ? <AboutSheet w={props.w} height={props.height} focused={true} /> : null}
		</div>
	);
}

// Publish the initial (idle) call state so VISE can read `shrike.911.call`
// from the start.
publishCall();

// The callback's size parameter is `height`, not `h`: esbuild treats a local
// `h` as the JSX factory and breaks the render call.
// The tree is rebuilt only when `treeKey` changes (tab, scene, focus, sheet,
// snapshot, language, clock, note): it is the *structure* key. Animations
// (page enter, sheet slide, focus glow) only write style fields of the cached
// tree's objects (`anim.*`, `ui/live.ts`); the kit compares each node's style
// with the last frame's and re-emits what changed, re-laying out only when a
// layout field moved.
let treeKey = "";
let tree: any = null;

shrike.phone.app(
	ID,
	LABEL,
	(w: number, height: number, taps: number, opened?: boolean) => {
		// Core learns the game's language on its first tick; pick a change up
		// here too so the very first frame is already in the right language.
		if (refreshLang()) {
			state.note = null;
			shrike.log("shrike 911: language " + lang());
		}
		const keys = shrike.phone.keys();
		if (opened) {
			shrike.log("shrike 911: open on the " + w + "x" + height + " display, tab " + state.tab);
			treeKey = "";
			resetBackground();
		} else {
			if (taps > 0) switchTab(1);
			for (const key of keys) onKey(key);
		}
		const contentH = height - STATUS_H - HINT_H - TABS_H;
		const enter = viewEnter();
		// The focus glow: ticked here, written into the live style objects of
		// the focused element (ui/live.ts) before the tree is rendered.
		const fid = focusedId(state.tab);
		const glow = focusGlow(fid);
		applyGlow(fid, glow);
		let sheet = 0;
		if (state.sheet === "about") {
			const t = shrike.anim.to("911.sheet", 1, { from: 0, duration: 240, ease: "outCubic" });
			t.tick();
			sheet = t.value;
		} else {
			shrike.anim.forget("911.sheet");
		}
		// Everything that changes the tree itself (not just a draw-time style).
		shrike.spanBegin("911.key");
		const key = [
			w,
			height,
			state.tab,
			state.scene,
			state.focus[state.tab],
			state.sheet || "",
			snapKey(),
			lang(),
			clockText(),
			state.note ? state.note.text + (state.note.ok ? "1" : "0") : "",
		].join("|");
		shrike.spanEnd();
		if (key !== treeKey || !tree) {
			anim.page = anim.sheetDim = anim.sheetCard = null;
			shrike.spanBegin("911.page");
			tree = <App w={w} height={height} page={buildPage(state.tab, contentH - 12)} />;
			shrike.spanEnd();
			treeKey = key;
		}
		if (anim.page) {
			anim.page.translateX = Math.round((1 - enter) * state.animDir * 56);
			anim.page.opacity = 0.35 + 0.65 * enter;
		}
		if (state.sheet === "about") {
			if (anim.sheetDim) anim.sheetDim.opacity = sheet;
			if (anim.sheetCard) {
				anim.sheetCard.opacity = sheet;
				anim.sheetCard.translateY = Math.round((1 - sheet) * 260);
			}
		}
		// The backdrop first (the custom picture or the plain colour), then the
		// app tree on top of it.
		drawBackground(w, height);
		render(tree, 0, 0, w, height, key);
	},
	{ keys: { back: "backspace" }, icon: "icon.png" },
);
