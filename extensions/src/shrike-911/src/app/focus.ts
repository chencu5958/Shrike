// Focus, tabs and key handling.

import { SETTINGS, services, tabs } from "../model/data";
import type { Tab } from "../model/types";
import { snap, state } from "./state";
import { activeScenes } from "./selectors";
import { chooseService, dial, dispatch, endCall, resetSettings, switchScene, toggle } from "./actions";

export function focusIds(tab: Tab): string[] {
	if (tab === "resp") {
		const ids: string[] = [];
		if (activeScenes().length) ids.push("scene");
		ids.push("dispatch:self");
		if (snap.scenes.some((s) => s.waypoint)) ids.push("dispatch:wp");
		return ids;
	}
	if (tab === "call") {
		if (state.ring > 0) return [];
		if (snap.call.state === "idle") return ["dial"];
		if (snap.call.state === "menu") return services().map((s) => "svc:" + s.key).concat(["hangup"]);
		return ["endcall"];
	}
	const ids: string[] = [];
	for (const g of SETTINGS) for (const r of g.rows) ids.push("set:" + r.key);
	ids.push("about", "reset");
	return ids;
}

export function focusedId(tab: Tab): string {
	const ids = focusIds(tab);
	let f = state.focus[tab];
	if (f < 0) f = 0;
	if (f >= ids.length) f = ids.length - 1;
	state.focus[tab] = f;
	return ids[f] || "";
}

export function moveFocus(delta: number): void {
	const ids = focusIds(state.tab);
	if (!ids.length) return;
	const n = ids.length;
	state.focus[state.tab] = (((state.focus[state.tab] + delta) % n) + n) % n;
}

export function switchTab(dir: number): void {
	const list = tabs();
	const i = list.findIndex((t) => t.id === state.tab);
	state.tab = list[(i + dir + list.length) % list.length].id;
	state.animDir = dir;
	state.viewN++;
	state.note = null;
	shrike.log("shrike 911: tab " + state.tab);
}

export function activate(): void {
	const fid = focusedId(state.tab);
	if (state.tab === "resp") {
		if (fid === "scene") switchScene(1);
		else if (fid === "dispatch:self") dispatch("self");
		else if (fid === "dispatch:wp") dispatch("wp");
	} else if (state.tab === "call") {
		if (fid === "dial") dial();
		else if (fid.startsWith("svc:")) chooseService(fid.slice(4));
		else if (fid === "hangup" || fid === "endcall") endCall();
	} else if (state.tab === "set") {
		if (fid === "about") {
			state.sheet = "about";
			shrike.log("shrike 911: about sheet");
		} else if (fid === "reset") resetSettings();
		else if (fid.startsWith("set:")) toggle(fid.slice(4));
	}
}

export function onKey(key: string): void {
	if (state.sheet === "about") {
		if (key === "accept" || key === "back") state.sheet = null;
		return;
	}
	if (key === "up") moveFocus(-1);
	else if (key === "down") moveFocus(1);
	else if (key === "left" || key === "right") {
		const dir = key === "left" ? -1 : 1;
		if (state.tab === "resp" && focusedId("resp") === "scene") switchScene(dir);
		else switchTab(dir);
	} else if (key === "accept") activate();
	else if (key === "back") {
		if (snap.call.state !== "idle") endCall();
		else shrike.phone.close();
	}
}
