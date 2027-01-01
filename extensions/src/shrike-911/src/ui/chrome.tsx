// Screen chrome of the 911 app: chips, the status bar, the tab bar, page
// headers and the action button.

import { h, TabBar as KitTabBar } from "@shrike/ui";
import { CLEAR, MUTED, PAD, STATUS_H, SURF2, TABS_H, TEXT } from "../theme";
import { px } from "../util";
import type { Tab } from "../model/types";
import { tabs } from "../model/data";
import { clockText } from "../app/state";

export function Chip(props: { text: string; color?: string; bg?: string; border?: string }) {
	return (
		<div
			style={{
				paddingX: px(8),
				paddingY: px(3),
				borderRadius: 999,
				backgroundColor: props.bg || SURF2,
				borderWidth: props.border ? 1 : 0,
				borderColor: props.border || CLEAR,
			}}
		>
			<div style={{ fontSize: px(11), fontWeight: 600, color: props.color || "#c6d2e4" }}>{props.text}</div>
		</div>
	);
}

export function StatusBar() {
	return (
		<div
			style={{
				height: STATUS_H,
				paddingX: 40,
				display: "flex",
				flexDirection: "row",
				justifyContent: "space-between",
				alignItems: "center",
			}}
		>
			<div style={{ fontSize: 22, fontWeight: 600, color: "rgba(255,255,255,0.86)" }}>{clockText()}</div>
			<div style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 10 }}>
				<div style={{ fontSize: 20, fontWeight: 600, color: "rgba(255,255,255,0.78)" }}>5G</div>
				<div
					style={{
						width: 36,
						height: 18,
						borderWidth: 2,
						borderColor: "rgba(255,255,255,0.55)",
						borderRadius: 5,
						padding: 2,
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
					}}
				>
					<div style={{ width: 24, height: 10, backgroundColor: "rgba(255,255,255,0.9)", borderRadius: 2 }} />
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
		<div
			style={{
				height: 100,
				paddingX: PAD,
				// The text sits at the top of the header's box, leaving a gap
				// above the first card (the badge rides along with the title).
				paddingBottom: 24,
				display: "flex",
				flexDirection: "row",
				justifyContent: "space-between",
				alignItems: "flex-end",
			}}
		>
			<div style={{ display: "flex", flexDirection: "column" }}>
				<div style={{ fontSize: 17, fontWeight: 700, color: MUTED }}>{props.kicker}</div>
				<div style={{ fontSize: 36, fontWeight: 700, color: TEXT, marginTop: 2 }}>{props.title}</div>
			</div>
			{props.badge ? props.badge : null}
		</div>
	);
}

export function ActionButton(props: { text: string; focused: boolean; glow?: number }) {
	// `glow` (0..1) fades the highlight in; the layout (border width) follows
	// `focused` so nothing shifts while it fades.
	const g = props.focused ? (props.glow ?? 1) : 0;
	return (
		<div
			style={{
				height: 84,
				borderRadius: 22,
				backgroundColor: "rgba(255,84,104," + (0.04 + 0.08 * g).toFixed(3) + ")",
				borderWidth: props.focused ? 2 : 1,
				borderColor: props.focused
					? "rgba(255,84,104," + (0.28 + 0.72 * g).toFixed(3) + ")"
					: "rgba(255,84,104,0.28)",
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				justifyContent: "center",
			}}
		>
			<div style={{ fontSize: 24, fontWeight: 700, color: "#ff9aa6" }}>{props.text}</div>
		</div>
	);
}
