// The About sheet of the settings tab.

import { h } from "@shrike/ui";
import { dict } from "../i18n";
import { anim } from "./anim";

export function aboutRows(): [string, string][] {
	const d = dict();
	return [
		[d.aboutAuthor, "chencu5958"],
		[d.aboutLicense, "MPL-2.0"],
		[d.aboutSource, "github.com/chencu5958/Shrike"],
	];
}

export function AboutSheet(props: { w: number; height: number; focused: boolean }) {
	const kids: any[] = [];
	const d = dict();
	aboutRows().forEach((row, i) => {
		if (i > 0) kids.push(<div class="divider--inset" />);
		kids.push(
			<div class="sheet-row">
				<div class="sheet-label">{row[0]}</div>
				<div class="sheet-value">{row[1]}</div>
			</div>,
		);
	});
	return (
		<div
			class="sheet-dim"
			style={
				// The dim layer and the card fade / slide in: the draw callback
				// mutates these two objects in place each frame (see anim.ts).
				(anim.sheetDim = { height: props.height })
			}
		>
			<div class="sheet-card" style={(anim.sheetCard = {})}>
				<div class="sheet-grab" />
				<div class="sheet-title">SHRIKE</div>
				<div class="sheet-tagline">{d.aboutTagline}</div>
				<div class="sheet-list">{kids}</div>
				<div class="sheet-powered">{d.aboutPowered}</div>
				<div class={props.focused ? "sheet-close sheet-close--on" : "sheet-close"}>
					<div class="sheet-close-text">{d.close}</div>
				</div>
			</div>
		</div>
	);
}
