// Tweens of the 911 screen: they are ticked by the draw callback, which has
// no dt; they read the host clock themselves (`shrike.now()`).

import { snap, state } from "../app/state";
import { currentScene } from "../app/selectors";

// The animated styles of the current tree. The kit draws a cached tree as is,
// so entrance / sheet animations mutate these objects in place each frame.
export const anim: { page: any; sheetDim: any; sheetCard: any } = { page: null, sheetDim: null, sheetCard: null };

// Animations are ticked by the draw callback, which has no dt: the tweens
// read the host clock themselves (`shrike.now()`).

/** Focus highlight fade-in (0..1) of the focus id `id` (the draw callback ticks it). */
export function focusGlow(id: string): number {
	if (lastGlow && lastGlow !== id) shrike.anim.forget("911.glow:" + lastGlow);
	lastGlow = id;
	const t = shrike.anim.to("911.glow:" + id, 1, { from: 0, duration: 150, ease: "outCubic" });
	t.tick();
	return t.value;
}
let lastGlow = "";

/** What is on screen: tab, scene (response) or call state (call). */
export function viewKey(): string {
	if (state.tab === "call") return "call:" + snap.call.state;
	if (state.tab === "resp") return "resp:" + (currentScene()?.id ?? "none");
	return state.tab;
}

/** 0..1 entrance of the current view: restarts on every tab / scene / call change. */
export function viewEnter(): number {
	const key = "911.view:" + state.viewN + ":" + viewKey();
	if (lastView && lastView !== key) shrike.anim.forget(lastView);
	lastView = key;
	const t = shrike.anim.to(key, 1, { from: 0, duration: 240, ease: "outCubic" });
	t.tick();
	return t.value;
}
let lastView = "";

/** The part of the snapshot the current tab draws (part of the tree cache key). */
export function snapKey(): string {
	if (state.tab === "set") return JSON.stringify(snap.settings);
	if (state.tab === "call") return JSON.stringify(snap.call);
	return JSON.stringify(snap.scenes);
}
