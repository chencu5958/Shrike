// The pages of the three tabs and the page assembler.

import { dict } from "../../i18n";
import type { Tab } from "../../model/types";
import { focusedId } from "../../app/focus";
import { state } from "../../app/state";
import { callBlocks } from "./call";
import { responseBlocks } from "./response";
import { setBlocks } from "./settings";
import type { Page } from "../block";

export function buildPage(tab: Tab, w: number, viewH: number): Page {
	const blocks = tab === "resp" ? responseBlocks(w) : tab === "call" ? callBlocks(w) : setBlocks(w);
	const fid = focusedId(tab);
	let y = 8;
	let focusTop = 0;
	let focusH = 0;
	// The first focusable block: the page header sits above it, so scrolling
	// back up to it has to stop with the header in view.
	let firstTop = -1;
	for (const b of blocks) {
		if (firstTop < 0 && (b.focus || (b.rows && b.rows.length))) firstTop = y;
		const hit = b.focus === fid || (Array.isArray(b.focus) && b.focus.indexOf(fid) >= 0);
		if (hit) {
			focusTop = y;
			focusH = b.h;
		} else if (b.rows) {
			// A row of a card: only the row has to be on screen, not the card.
			const row = b.rows.find((r) => r.id === fid);
			if (row) {
				focusTop = y + row.top;
				focusH = row.h;
			}
		}
		y += b.h;
	}
	let scroll = state.scroll[tab];
	const keep = firstTop < 0 ? 0 : firstTop - 8;
	if (focusTop - keep < scroll) scroll = Math.max(0, focusTop - keep);
	if (focusTop + focusH > scroll + viewH) scroll = focusTop + focusH - viewH;
	const max = Math.max(0, y - viewH);
	if (scroll > max) scroll = max;
	if (scroll < 0) scroll = 0;
	state.scroll[tab] = scroll;
	return { blocks, total: y, scroll };
}

export function hintText(): string {
	const d = dict();
	if (state.sheet === "about") return d.hintClose;
	if (state.tab === "call" && state.ring > 0) return d.hintCancel;
	if (state.tab === "resp" && focusedId("resp") === "scene") return d.hintScene;
	return d.hintPage;
}
