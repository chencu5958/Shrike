// App state, the once-a-second clock tick and the app bus glue.

import { dict, lang, refreshLang } from "../i18n";
import { playCue } from "../audio";
import type { Call, Note, Scene, Snapshot, Tab, Unit } from "../model/types";
import { sceneName } from "../model/data";
import { core } from "../model/core";
import { pad2 } from "../util";

export const state = {
	tab: "resp" as Tab,
	scene: 0,
	note: null as Note | null,
	sheet: null as "about" | null,
	// Direction of the last view change (+1 right/forward, -1 left/back) and
	// a counter that restarts the entrance animation on every change.
	animDir: 1,
	viewN: 0,
	focus: { resp: 0, call: 0, set: 0 } as Record<Tab, number>,
	scroll: { resp: 0, call: 0, set: 0 } as Record<Tab, number>,
	// Seconds left of the ringing phase after 911 is dialled: the call tab
	// shows "Calling 911…" until it runs out and the operator answers.
	ring: 0,
};

/** The latest snapshot from the core. */
export let snap: Snapshot = core.state();

/** Replace the latest snapshot (the actions get a new one from the core). */
export function setSnap(next: Snapshot): void {
	snap = next;
}

// ---------------------------------------------------------------------------
// Clock: the core is advanced once per second (ETAs, fleeing suspects)
// ---------------------------------------------------------------------------

let secondAcc = 0;

/** Advance the core clock: `tickSecond` runs once per whole second. */
export function tick(dt: number): void {
	secondAcc += dt;
	while (secondAcc >= 1) {
		secondAcc -= 1;
		tickSecond();
	}
}

// The game's world clock (`shrike.game.clock()`): the status bar shows the
// world's "HH:MM", refreshed once per second. "--:--" until the host answers
// once.
let clock = "--:--";

export function clockText(): string {
	const t = shrike.game.clock();
	if (t) {
		clock = pad2(t.hour) + ":" + pad2(t.minute);
	}
	return clock;
}

/** The unit a sent call is waiting for. */
export function sentUnit(): Unit | null {
	const c = snap.call;
	if (c.state !== "sent" || !c.unit) return null;
	for (const sc of snap.scenes) {
		const u = sc.units.find((x) => x.id === c.unit);
		if (u) return u;
	}
	return null;
}

/** What the bus topic `shrike.911.call` depends on. */
export function callKey(): string {
	const c = snap.call;
	const u = sentUnit();
	return [c.state, c.service || "", c.unit || "", u ? u.status : "", u ? u.eta : ""].join("|");
}

let lastCallKey = "";

function tickSecond(): void {
	clockText();
	// The game's language can change (rare: it usually needs a restart); the
	// dictionary follows it. Notes are dropped: they are in the old language.
	if (refreshLang()) {
		state.note = null;
		shrike.log("shrike 911: language " + lang());
		publishCall();
	}
	const wasSent = snap.call.state === "sent";
	snap = core.advance(1);
	// The call ends by itself when the response it sent is over: the phone
	// hangs up (the old Lua phone played the same sound there).
	if (wasSent && snap.call.state === "idle") playCue("hangup");
	// The ring runs out: the operator picks up.
	if (state.ring > 0) {
		state.ring -= 1;
		if (state.ring === 0) playCue("answer");
	}
	if (callKey() !== lastCallKey) publishCall();
}


export function setNote(text: string, ok: boolean): void {
	state.note = { text, ok, tab: state.tab };
}

export function publishCall(): void {
	const c = snap.call;
	const sc = snap.scenes[0];
	lastCallKey = callKey();
	const u = sentUnit();
	if (c.state === "sent" && u) {
		shrike.bus.publish("shrike.911.call", {
			state: "sent",
			service: c.service || "",
			unit: u.name,
			eta: u.eta,
			scene: sceneName(sc),
			sceneId: sc.id,
		});
	} else {
		shrike.bus.publish("shrike.911.call", { state: c.state, scene: sceneName(sc), sceneId: sc.id });
	}
}
