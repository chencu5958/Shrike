// The About sheet of the settings tab.

import { h } from "@shrike/ui";
import { dict } from "../i18n";
import { LINE, MUTED, SURF, SURF2, TEXT } from "../theme";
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
		if (i > 0) kids.push(<div style={{ height: 1, backgroundColor: "rgba(255,255,255,0.05)" }} />);
		kids.push(
			<div
				style={{
					height: 52,
					display: "flex",
					flexDirection: "row",
					justifyContent: "space-between",
					alignItems: "center",
				}}
			>
				<div style={{ fontSize: 21, color: MUTED }}>{row[0]}</div>
				<div style={{ fontSize: 21, fontWeight: 600, color: TEXT }}>{row[1]}</div>
			</div>,
		);
	});
	return (
		<div
			style={
				(anim.sheetDim = {
					position: "absolute",
					left: 0,
					top: 0,
					width: "100%",
					height: props.height,
					// The dim layer keeps its colour and fades through `opacity`
					// (a draw-time field: the kit sends the cached ops again
					// while the value stays the same).
					backgroundColor: "rgba(3,6,12,0.68)",
					opacity: 0,
					overflow: "hidden",
					display: "flex",
					flexDirection: "column",
					justifyContent: "flex-end",
				})
			}
		>
			<div
				style={
					(anim.sheetCard = {
						height: 620,
						opacity: 0,
						translateY: 260,
						backgroundColor: "#0e1523",
						borderWidth: 1,
						borderColor: LINE,
						borderRadius: 44,
						paddingX: 34,
						paddingTop: 20,
						paddingBottom: 34,
						display: "flex",
						flexDirection: "column",
						alignItems: "center",
					})
				}
			>
				<div style={{ width: 68, height: 8, borderRadius: 4, backgroundColor: "rgba(255,255,255,0.2)" }} />
				<div style={{ fontSize: 36, fontWeight: 700, color: TEXT, marginTop: 26 }}>SHRIKE</div>
				<div style={{ fontSize: 21, color: MUTED, marginTop: 4 }}>{d.aboutTagline}</div>
				<div
					style={{
						width: "100%",
						marginTop: 26,
						borderRadius: 28,
						backgroundColor: SURF,
						borderWidth: 1,
						borderColor: LINE,
						paddingX: 24,
						paddingY: 4,
					}}
				>
					{kids}
				</div>
				<div style={{ fontSize: 21, fontWeight: 600, color: "#a9b8cf", marginTop: 20 }}>
					{d.aboutPowered}
				</div>
				<div
					style={{
						width: "100%",
						height: 80,
						marginTop: 22,
						borderRadius: 24,
						backgroundColor: SURF2,
						borderWidth: props.focused ? 2 : 1,
						borderColor: props.focused ? "rgba(77,163,255,1)" : LINE,
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
						justifyContent: "center",
					}}
				>
					<div style={{ fontSize: 24, fontWeight: 700, color: "#cfe2ff" }}>{d.close}</div>
				</div>
			</div>
		</div>
	);
}
