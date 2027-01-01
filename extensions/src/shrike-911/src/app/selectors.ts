// What the response tab shows: the scenes with something going on.

import type { Scene } from "../model/types";
import { snap, state } from "./state";

export function activeScenes(): Scene[] {
	return snap.scenes.filter(
		(s) =>
			s.units.length > 0 ||
			s.shooters > 0 ||
			s.evading > 0 ||
			s.fire > 0 ||
			s.injured > 0 ||
			s.blocked > 0 ||
			s.water,
	);
}

/** The scene the response tab shows: the selected one when it is active, else the first active one; null when nothing is going on (the page then shows "no active scene", like the old Lua UI). */
export function currentScene(): Scene | null {
	const list = activeScenes();
	if (!list.length) return null;
	const cur = snap.scenes[state.scene];
	if (cur && list.indexOf(cur) >= 0) return cur;
	return list[0];
}
