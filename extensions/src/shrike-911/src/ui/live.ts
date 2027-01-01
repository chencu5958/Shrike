// The styles that the focus glow drives.
//
// The kit keeps a cached tree between frames and compares every node's style
// with the previous frame's: a node whose style object changed is drawn again
// without rebuilding the tree. The glow is therefore no longer part of the
// render key: the draw callback calls `applyGlow(focused, glow)` every frame,
// which writes the current values (focused or not) into these stable style
// objects; the views hand the object to the element with `style={...}`.
import type { Style } from "@shrike/ui";
import { BLUE, LINE, RED, SET_ROW_H, SURF, WHITE, rgba } from "../theme";
import { SETTINGS, services } from "../model/data";

const live = new Map<string, Style>();

/** The stable style object of one element (created on first use). */
export function liveStyle(id: string): Style {
	let s = live.get(id);
	if (!s) {
		s = {};
		live.set(id, s);
	}
	return s;
}

function write(id: string, props: Style): void {
	Object.assign(liveStyle(id), props);
}

/** The red confirm button: `on` = focused, `g` = glow 0..1. */
function action(id: string, on: boolean, g: number): void {
	const k = on ? g : 0;
	write(id, {
		backgroundColor: rgba(RED, 0.04 + 0.08 * k),
		borderWidth: on ? 2 : 1,
		borderColor: rgba(RED, 0.28 + 0.72 * k),
	});
}

/** Write the focus state of every glow-driven element of the app. */
export function applyGlow(fid: string, g: number): void {
	// Response tab.
	const onScene = fid === "scene";
	write("scene.switch", { borderColor: onScene ? rgba(BLUE, g) : LINE });
	write(
		"scene.card",
		onScene
			? { backgroundColor: rgba(BLUE, 0.06 + 0.07 * g), borderWidth: 2, borderColor: rgba(BLUE, g) }
			: { backgroundColor: rgba(WHITE, 0.06), borderWidth: 1, borderColor: LINE },
	);
	const onSelf = fid === "dispatch:self";
	write("dispatch.self", { borderWidth: onSelf ? 3 : 0, borderColor: rgba(WHITE, onSelf ? g : 1) });
	const onWp = fid === "dispatch:wp";
	write("dispatch.wp", { borderWidth: onWp ? 3 : 1, borderColor: onWp ? rgba(BLUE, g) : LINE });
	// Call tab.
	const onDial = fid === "dial";
	write("dial", { borderWidth: onDial ? 5 : 0, borderColor: rgba(WHITE, onDial ? g : 1) });
	for (const s of services()) {
		const on = fid === "svc:" + s.key;
		write("svc." + s.key, {
			backgroundColor: on ? rgba(BLUE, 0.07 * g) : SURF,
			borderWidth: on ? 2 : 1,
			borderColor: on ? rgba(BLUE, g) : LINE,
		});
	}
	action("action.hangup", fid === "hangup", g);
	action("action.endcall", fid === "endcall", g);
	action("action.reset", fid === "reset", g);
	// Settings tab.
	for (const group of SETTINGS) {
		for (const r of group.rows) {
			const on = fid === "set:" + r.key;
			write("row." + r.key, {
				height: SET_ROW_H,
				borderWidth: on ? 2 : 0,
				// Unfocused rows are fully transparent (matches the .set-row base).
				borderColor: on ? rgba(BLUE, g) : "rgba(0,0,0,0)",
				backgroundColor: on ? rgba(BLUE, 0.1 * g) : "rgba(0,0,0,0)",
			});
		}
	}
	write("row.about", fid === "about" ? { borderWidth: 2, borderColor: rgba(BLUE, g) } : { borderWidth: 1, borderColor: LINE });
}
