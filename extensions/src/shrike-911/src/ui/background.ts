// The phone display's backdrop: a custom picture in the extension's assets,
// `bg-shrike.jpg` or `bg-shrike.png` — the same two names the old Lua phone
// looked for, and the package ships `bg-shrike.jpg` (768 x 1344) as the
// default. The picture is drawn edge to edge under a dark scrim so the panel
// text keeps its contrast; without one the plain app colour is used.
//
// To customise: drop your own `bg-shrike.jpg` / `.png` (portrait, up to
// 2048 px a side) next to the bundle, or delete both for the plain backdrop.
// The choice is made again every time the app is opened, and a file that
// disappears while the app is open falls back to the plain colour.
import { BG_RGB } from "../theme";

const NAMES = ["bg-shrike.jpg", "bg-shrike.png"];
/** Index into NAMES of the file in use; -1: none; -2: not probed yet. */
let index = -2;

/** Forget the loaded file: the next frame probes the assets again. */
export function resetBackground(): void {
	index = -2;
}

function scrim(w: number, h: number): void {
	// Pure black at partial alpha only darkens the picture; a tinted scrim
	// lifted the blacks (the old Lua phone found the same).
	shrike.ui.rect(0, 0, w, h, 0, 0, 0, 0.38);
}

function plain(w: number, h: number): void {
	shrike.ui.rect(0, 0, w, h, BG_RGB[0], BG_RGB[1], BG_RGB[2], 1);
}

function probe(w: number, h: number): boolean {
	for (let i = 0; i < NAMES.length; i++) {
		if (shrike.ui.picture("911.bg", NAMES[i], 0, 0, w, h, 1, 2048)) {
			index = i;
			shrike.log("shrike 911: background assets/" + NAMES[i]);
			return true;
		}
	}
	index = -1;
	shrike.log("shrike 911: background: assets/bg-shrike.jpg / .png not found, using the plain background");
	return false;
}

/** Draw the backdrop for this frame (before the app tree is drawn). */
export function drawBackground(w: number, h: number): void {
	if (index === -2) {
		if (!probe(w, h)) {
			plain(w, h);
			return;
		}
	} else if (index >= 0 && !shrike.ui.picture("911.bg", NAMES[index], 0, 0, w, h, 1, 2048)) {
		// The file went away (or broke): look for one again.
		index = -2;
		drawBackground(w, h);
		return;
	}
	if (index >= 0) scrim(w, h);
	else plain(w, h);
}
