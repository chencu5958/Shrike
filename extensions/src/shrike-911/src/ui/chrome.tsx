// Screen chrome of the 911 app: chips, the status bar, the tab bar, page
// headers and the action button.

import { h, TabBar as KitTabBar, type Style } from "@shrike/ui";
import { STATUS_H, TABS_H } from "../theme";
import type { Tab } from "../model/types";
import { tabs } from "../model/data";
import { clockText } from "../app/state";

/** Colour tones of a chip: the box and the text of one semantic state. */
export type Tone = "neutral" | "danger" | "fire" | "ok" | "warn" | "info";

export function Chip(props: { text: string; tone?: Tone }) {
	const tone = props.tone || "neutral";
	return (
		<div class={"chip" + (tone !== "neutral" ? " chip--" + tone : "")}>
			<div class={"chip-text" + (tone !== "neutral" ? " chip-text--" + tone : "")}>{props.text}</div>
		</div>
	);
}

export function StatusBar() {
	return (
		<div class="status" style={{ height: STATUS_H }}>
			<div class="status-clock">{clockText()}</div>
			<div class="status-right">
				<div class="status-net">5G</div>
				<div class="status-battery">
					<div class="status-battery-fill" />
				</div>
			</div>
		</div>
	);
}

export function TabBar(props: { tab: Tab; w: number }) {
	// Kestrel UI Engine's TabBar: the pill slides between the tabs and the
	// labels light up as it passes under them.
	return KitTabBar({ tabs: tabs(), active: props.tab, width: props.w, height: TABS_H, pillWidth: 116, key: "911" });
}

export function PageHeader(props: { kicker: string; title: string; badge?: any }) {
	return (
		<div class="page-header">
			<div class="page-header-text">
				<div class="page-header-kicker">{props.kicker}</div>
				<div class="page-header-title">{props.title}</div>
			</div>
			{props.badge ? props.badge : null}
		</div>
	);
}

export function ActionButton(props: { text: string; style: Style }) {
	// `style` is the button's live style object (`liveStyle("action.<id>")`):
	// the draw callback writes the focus glow into it every frame (live.ts).
	return (
		<div class="action-button" style={props.style}>
			<div class="action-button-text">{props.text}</div>
		</div>
	);
}
