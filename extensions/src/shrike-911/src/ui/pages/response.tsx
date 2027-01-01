// The response tab: the current scene, its units and the dispatch buttons.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { DIM, GOLD, GREEN, LINE, MUTED, PAD, RADIUS, SURF, SURF2, TEXT } from "../../theme";
import { activeScenes, currentScene } from "../../app/selectors";
import { focusedId } from "../../app/focus";
import { snap, state } from "../../app/state";
import { sceneName, sceneSub, tierName } from "../../model/data";
import { focusGlow } from "../anim";
import type { Block } from "../block";
import { Chip, PageHeader } from "../chrome";
import { ListCard, listCardH } from "../units";

export function responseBlocks(w: number): Block[] {
	const list = activeScenes();
	const sc = currentScene();
	const d = dict();
	const fid = focusedId("resp");
	const glow = focusGlow(fid);
	const total = snap.scenes.reduce((n, s) => n + s.units.length, 0);
	const evading = sc ? sc.evading > 0 : false;
	const enr = sc ? sc.units.filter((u) => u.status === "enroute").length : 0;
	const blocks: Block[] = [];
	blocks.push({
		h: 100,
		node: (
			<PageHeader
				kicker={d.kickerResponse}
				title={d.titleResponse}
				badge={
					<div
						style={{
							display: "flex",
							flexDirection: "row",
							alignItems: "center",
							gap: 8,
							paddingX: 18,
							paddingY: 8,
							borderRadius: 999,
							backgroundColor: "rgba(255,255,255,0.06)",
							borderWidth: 1,
							borderColor: LINE,
						}}
					>
						<div style={{ width: 12, height: 12, borderRadius: 999, backgroundColor: GREEN }} />
						<div style={{ fontSize: 19, fontWeight: 600, color: "#a9b8cf" }}>
							{d.sceneBadge(list.length, total)}
						</div>
					</div>
				}
			/>
		),
	});
	const onScene = fid === "scene";
	const switcher = (label: string, dim: boolean) => (
		<div
			style={{
				width: 46,
				height: 46,
				borderRadius: 16,
				backgroundColor: SURF2,
				borderWidth: 1,
				borderColor: onScene ? "rgba(77,163,255," + glow.toFixed(3) + ")" : LINE,
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				justifyContent: "center",
			}}
		>
			<div style={{ fontSize: 26, fontWeight: 700, color: dim ? DIM : TEXT }}>{label}</div>
		</div>
	);
	blocks.push(
		sc
			? {
				h: 264,
				focus: "scene",
				node: (
			<div style={{ height: 264, paddingX: PAD }}>
				<div
					style={{
						height: 258,
						borderRadius: RADIUS,
						padding: 20,
						backgroundColor: onScene ? "rgba(77,163,255," + (0.06 + 0.07 * glow).toFixed(3) + ")" : "rgba(255,255,255,0.06)",
						borderWidth: onScene ? 2 : 1,
						borderColor: onScene ? "rgba(77,163,255," + glow.toFixed(3) + ")" : LINE,
						display: "flex",
						flexDirection: "column",
					}}
				>
					<div
						style={{
							display: "flex",
							flexDirection: "row",
							justifyContent: "space-between",
							alignItems: "center",
						}}
					>
						<div style={{ fontSize: 18, fontWeight: 700, color: MUTED }}>{d.currentScene}</div>
						<div style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 8 }}>
							{switcher("<", snap.scenes.length < 2)}
							<div style={{ width: 60, textAlign: "center", fontSize: 21, fontWeight: 700, color: MUTED }}>
								{state.scene + 1}/{snap.scenes.length}
							</div>
							{switcher(">", snap.scenes.length < 2)}
						</div>
					</div>
					<div style={{ fontSize: 34, fontWeight: 700, color: TEXT, marginTop: 6 }}>{sceneName(sc)}</div>
					<div style={{ fontSize: 20, color: MUTED, marginTop: 2 }}>{sceneSub(sc)}</div>
					<div
						style={{
							display: "flex",
							flexDirection: "row",
							alignItems: "center",
							gap: 16,
							marginTop: 12,
						}}
					>
						<div style={{ flexGrow: 1, display: "flex", flexDirection: "row", gap: 8 }}>
							{[0, 1, 2, 3, 4].map((i) => (
								<div
									style={{
										flexGrow: 1,
										height: 10,
										borderRadius: 5,
										backgroundColor:
											i < sc.tier
												? evading
													? "rgba(255,194,75,0.45)"
													: GOLD
												: "rgba(255,255,255,0.1)",
									}}
								/>
							))}
						</div>
						<div
							style={{
								fontSize: 20,
								fontWeight: 700,
								color: evading ? "#ffb3bd" : "#ffd27a",
							}}
						>
							{evading ? d.fleeing(sc.evading) : tierName(sc.tier)}
						</div>
					</div>
					<div style={{ display: "flex", flexDirection: "row", gap: 10, marginTop: 12 }}>
						{sc.shooters > 0 ? (
							<Chip
								text={d.shooters(sc.shooters)}
								color="#ff909c"
								bg="rgba(255,84,104,0.16)"
								border="rgba(255,84,104,0.25)"
							/>
						) : null}
						{sc.fire > 0 ? (
							<Chip
								text={d.fireChip(sc.fire)}
								color="#ffb36b"
								bg="rgba(232,102,42,0.16)"
								border="rgba(232,102,42,0.25)"
							/>
						) : null}
						{sc.injured > 0 ? (
							<Chip
								text={d.injuredChip(sc.injured)}
								color="#8fe3c0"
								bg="rgba(56,217,138,0.14)"
								border="rgba(56,217,138,0.25)"
							/>
						) : null}
						{sc.blocked > 0 ? (
							<Chip
								text={d.blockedChip(sc.blocked)}
								color="#ffd27a"
								bg="rgba(255,194,75,0.14)"
								border="rgba(255,194,75,0.25)"
							/>
						) : null}
						{sc.water ? (
							<Chip
								text={d.waterChip}
								color="#8fc7ff"
								bg="rgba(77,163,255,0.16)"
								border="rgba(77,163,255,0.25)"
							/>
						) : null}
						{enr > 0 ? (
							<Chip
								text={d.enrouteChip(enr)}
								color="#8fc7ff"
								bg="rgba(77,163,255,0.16)"
								border="rgba(77,163,255,0.25)"
							/>
						) : null}
						<Chip text={d.unitsChip(sc.units.length)} />
					</div>
				</div>
			</div>
		),
			}
			: {
				h: 264,
				node: (
					<div style={{ height: 264, paddingX: PAD }}>
						<div
							style={{
								height: 258,
								borderRadius: RADIUS,
								padding: 20,
								backgroundColor: "rgba(255,255,255,0.06)",
								borderWidth: 1,
								borderColor: LINE,
								display: "flex",
								flexDirection: "column",
								alignItems: "center",
								justifyContent: "center",
								gap: 10,
							}}
						>
							<div style={{ fontSize: 30, fontWeight: 700, color: TEXT }}>{d.noScene}</div>
							<div style={{ fontSize: 21, color: MUTED }}>{d.noSceneSub}</div>
						</div>
					</div>
				),
			},
	);
	blocks.push({
		h: 54,
		node: (
			<div
				style={{
					height: 54,
					paddingX: PAD + 6,
					display: "flex",
					flexDirection: "row",
					justifyContent: "space-between",
					alignItems: "center",
				}}
			>
				<div style={{ fontSize: 18, fontWeight: 700, color: MUTED }}>{d.unitsTitle}</div>
				<div style={{ fontSize: 20, color: DIM }}>{sc && sc.units.length ? d.sortedByDistance : ""}</div>
			</div>
		),
	});
	blocks.push({ h: listCardH(sc ? sc.units.length : 0) + 8, node: <ListCard units={sc ? sc.units : []} /> });

	const wpScene = snap.scenes.find((s) => s.waypoint);
	const note = state.note && state.note.tab === "resp" ? state.note : null;
	const onSelf = fid === "dispatch:self";
	const onWp = fid === "dispatch:wp";
	const cardH = note ? 262 : 228;
	blocks.push({
		h: cardH + 14,
		focus: ["dispatch:self", "dispatch:wp"],
		node: (
			<div style={{ height: cardH + 14, paddingX: PAD }}>
				<div
					style={{
						height: cardH,
						borderRadius: RADIUS,
						padding: 20,
						backgroundColor: SURF,
						borderWidth: 1,
						borderColor: LINE,
						display: "flex",
						flexDirection: "column",
					}}
				>
					<div style={{ fontSize: 18, fontWeight: 700, color: MUTED }}>{d.dispatchTitle}</div>
					<div
						style={{
							height: 72,
							marginTop: 10,
							borderRadius: 22,
							background: "linear-gradient(180deg, #5ab0ff, #2f8ef0)",
							borderWidth: onSelf ? 3 : 0,
							borderColor: "rgba(255,255,255," + (onSelf ? glow : 1).toFixed(3) + ")",
							display: "flex",
							flexDirection: "row",
							alignItems: "center",
							justifyContent: "center",
						}}
					>
						<div style={{ fontSize: 24, fontWeight: 700, color: "#04101f" }}>{d.dispatchSelf}</div>
					</div>
					{wpScene ? (
						<div
							style={{
								height: 66,
								marginTop: 10,
								borderRadius: 22,
								backgroundColor: SURF2,
								borderWidth: onWp ? 3 : 1,
								borderColor: onWp ? "rgba(77,163,255," + glow.toFixed(3) + ")" : LINE,
								display: "flex",
								flexDirection: "row",
								alignItems: "center",
								justifyContent: "center",
							}}
						>
							<div style={{ fontSize: 22, fontWeight: 600, color: "#cfe2ff" }}>
								{d.dispatchWp}
							</div>
						</div>
					) : null}
					{note ? (
						<div style={{ fontSize: 19, color: note.ok ? "#6ee7ae" : "#ff909c", marginTop: 8 }}>
							{note.text}
						</div>
					) : null}
				</div>
			</div>
		),
	});
	return blocks;
}
