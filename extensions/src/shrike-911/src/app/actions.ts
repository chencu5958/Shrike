// Actions: each goes through the core, confirms with a toast and logs.

import { dict } from "../i18n";
import { playCue } from "../audio";
import { allRows, service, STORE_KEY } from "../model/data";
import { core } from "../model/core";
import { publishCall, setNote, setSnap, snap, state } from "./state";
import { activeScenes, currentScene } from "./selectors";

/** How long the phone rings before the operator answers (the old Lua phone waited 3.05 s). */
const RING_SECONDS = 3;

export function switchScene(dir: number): void {
	const list = activeScenes();
	if (list.length < 2) return;
	const cur = currentScene();
	const i = cur ? list.indexOf(cur) : 0;
	const next = list[(i + dir + list.length) % list.length];
	state.scene = snap.scenes.indexOf(next);
	state.animDir = dir;
	state.viewN++;
	shrike.log("shrike 911: scene " + next.id);
}

export function dispatch(target: "self" | "wp"): void {
	const sc = target === "wp" ? snap.scenes.find((s) => s.waypoint) : snap.scenes[0];
	if (!sc) return;
	setSnap(core.dispatch(target));
	const after = target === "wp" ? snap.scenes.find((s) => s.waypoint) : snap.scenes[0];
	const name = after && after.units.length ? after.units[after.units.length - 1].name : "";
	const msg = dict().dispatched(name);
	playCue(name ? "police" : "busy");
	setNote(msg, true);
	shrike.log("shrike 911: dispatch " + name + " -> " + sc.id);
	shrike.toast(msg, "success");
}

export function dial(): void {
	setSnap(core.dial());
	state.animDir = 1;
	state.viewN++;
	state.focus.call = 0;
	shrike.log("shrike 911: dial 911");
	// Ring first: the call tab shows "Calling 911…" for RING_SECONDS, then the
	// operator answers and the service menu appears.
	if (snap.call.state === "menu") {
		state.ring = RING_SECONDS;
		playCue("ring");
	}
	publishCall();
}

export function chooseService(key: string): void {
	const v = service(key);
	if (!v) return;
	setSnap(core.choose(key));
	playCue(snap.call.state === "sent" && (key === "police" || key === "fire" || key === "ems") ? key : "busy");
	state.animDir = 1;
	state.viewN++;
	state.focus.call = 0;
	shrike.log("shrike 911: call sent to " + key + " (" + v.unit + ")");
	shrike.toast(dict().serviceDispatched(v.label, v.unit, v.eta), "success");
	publishCall();
}

export function endCall(): void {
	if (snap.call.state === "idle") return;
	// Hanging up while the operator is on the line says goodbye; a call that
	// is still ringing, or was already sent, just clicks off.
	playCue(snap.call.state === "menu" && state.ring === 0 ? "bye" : "hangup");
	state.ring = 0;
	setSnap(core.hangup());
	state.focus.call = 0;
	state.animDir = -1;
	state.viewN++;
	shrike.toast(dict().callEnded, "info");
	shrike.log("shrike 911: call ended");
	publishCall();
}

export function saveSettings(): void {
	shrike.storage.plain.set(STORE_KEY, snap.settings);
}

export function toggle(key: string): void {
	const row = allRows().find((r) => r.key === key);
	if (!row) return;
	const on = !snap.settings[key];
	setSnap(core.set(key, on));
	saveSettings();
	const d = dict();
	setNote(d.updated(row.label, on), true);
	shrike.log("shrike 911: setting " + key + " = " + on);
	shrike.toast(d.toggled(row.label, on), "info");
}

export function resetSettings(): void {
	setSnap(core.reset());
	saveSettings();
	const msg = dict().reset;
	setNote(msg, true);
	shrike.log("shrike 911: settings reset to defaults");
	shrike.toast(msg, "success");
}

