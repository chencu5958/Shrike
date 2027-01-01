// The settings tab: grouped switches, About and reset.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { BLUE_D, CLEAR, DIM, LINE, MUTED, PAD, RADIUS, SURF, SURF2, TEXT, WHITE } from "../../theme";
import { focusedId } from "../../app/focus";
import { snap, state } from "../../app/state";
import { SETTINGS, settingGroups } from "../../model/data";
import { focusGlow } from "../anim";
import type { Block } from "../block";
import { ActionButton, Chip, PageHeader } from "../chrome";

const SET_ROW_H = 104;

export function setBlocks(w: number): Block[] {
	const blocks: Block[] = [];
	const d = dict();
	blocks.push({
		h: 100,
		node: (
			<PageHeader
				kicker={d.kickerSettings}
				title={d.titleSettings}
				badge={
					<div
						style={{
							paddingX: 18,
							paddingY: 8,
							borderRadius: 999,
							backgroundColor: "rgba(255,255,255,0.06)",
							borderWidth: 1,
							borderColor: LINE,
						}}
					>
						<div style={{ fontSize: 19, fontWeight: 600, color: "#a9b8cf" }}>{d.appliesNow}</div>
					</div>
				}
			/>
		),
	});
	const fid = focusedId("set");
	const glow = focusGlow(fid);
	for (const g of settingGroups()) {
		blocks.push({
			h: 58,
			node: (
				<div
					style={{
						height: 58,
						paddingX: PAD + 6,
						display: "flex",
						flexDirection: "row",
						justifyContent: "space-between",
						alignItems: "center",
					}}
				>
					<div style={{ fontSize: 18, fontWeight: 700, color: MUTED }}>{g.title}</div>
					{g.beta ? (
						<Chip
							text={d.beta}
							color="#ffd27a"
							bg="rgba(255,194,75,0.14)"
							border="rgba(255,194,75,0.25)"
						/>
					) : null}
				</div>
			),
		});
		if (g.beta) {
			blocks.push({
				h: 46,
				node: (
					<div style={{ height: 46, paddingX: PAD + 6, fontSize: 19, color: DIM }}>
						{d.betaNote}
					</div>
				),
			});
		}
		const n = g.rows.length;
		const cardH = n * SET_ROW_H + (n - 1) + 6;
		const kids: any[] = [];
		g.rows.forEach((r, i) => {
			if (i > 0) {
				kids.push(<div style={{ height: 1, backgroundColor: "rgba(255,255,255,0.05)", marginX: 22 }} />);
			}
			const on = snap.settings[r.key];
			const focused = fid === "set:" + r.key;
			const rowGlow = focused ? glow : 0;
			kids.push(
				<div
					style={{
						height: SET_ROW_H,
						borderRadius: 24,
						borderWidth: focused ? 2 : 0,
						borderColor: "rgba(77,163,255," + rowGlow.toFixed(3) + ")",
						backgroundColor: focused ? "rgba(77,163,255," + (0.10 * rowGlow).toFixed(3) + ")" : CLEAR,
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
						gap: 16,
						paddingX: focused ? 20 : 22,
					}}
				>
					<div style={{ flexGrow: 1, display: "flex", flexDirection: "column" }}>
						<div style={{ fontSize: 26, fontWeight: 600, color: TEXT }}>{r.label}</div>
						<div style={{ fontSize: 19, color: MUTED, marginTop: 2 }}>{r.desc}</div>
					</div>
					<div
						style={{
							width: 78,
							height: 46,
							borderRadius: 999,
							backgroundColor: on ? BLUE_D : "rgba(255,255,255,0.14)",
							padding: 4,
							display: "flex",
							flexDirection: "row",
							justifyContent: on ? "flex-end" : "flex-start",
							alignItems: "center",
						}}
					>
						<div style={{ width: 38, height: 38, borderRadius: 999, backgroundColor: WHITE }} />
					</div>
				</div>,
			);
		});
		blocks.push({
			h: cardH + 10,
			rows: g.rows.map((r, i) => ({ id: "set:" + r.key, top: i * (SET_ROW_H + 1) - 6, h: SET_ROW_H + 12 })),
			node: (
				<div style={{ height: cardH + 10, paddingX: PAD }}>
					<div
						style={{
							height: cardH,
							borderRadius: RADIUS,
							backgroundColor: SURF,
							borderWidth: 1,
							borderColor: LINE,
							paddingY: 2,
						}}
					>
						{kids}
					</div>
				</div>
			),
		});
	}
	const onAbout = fid === "about";
	blocks.push({
		h: 126,
		focus: "about",
		node: (
			<div style={{ height: 126, paddingX: PAD }}>
				<div
					style={{
						height: 104,
						borderRadius: RADIUS,
						backgroundColor: SURF,
						borderWidth: onAbout ? 2 : 1,
						borderColor: onAbout ? "rgba(77,163,255," + glow.toFixed(3) + ")" : LINE,
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
						gap: 16,
						paddingX: 22,
					}}
				>
					<div style={{ flexGrow: 1, display: "flex", flexDirection: "column" }}>
						<div style={{ fontSize: 26, fontWeight: 600, color: TEXT }}>{d.aboutTitle}</div>
						<div style={{ fontSize: 19, color: MUTED, marginTop: 2 }}>{d.aboutSub}</div>
					</div>
					<div style={{ fontSize: 28, fontWeight: 700, color: DIM }}>{">"}</div>
				</div>
			</div>
		),
	});
	const onReset = fid === "reset";
	blocks.push({
		h: 112,
		focus: "reset",
		node: (
			<div style={{ height: 112, paddingX: PAD }}>
				<ActionButton text={d.resetAll} focused={onReset} glow={glow} />
			</div>
		),
	});
	const note = state.note && state.note.tab === "set" ? state.note : null;
	blocks.push({
		h: 64,
		node: (
			<div
				style={{
					height: 64,
					paddingX: PAD + 6,
					textAlign: "center",
					fontSize: 20,
					color: note ? (note.ok ? "#6ee7ae" : "#ff909c") : MUTED,
				}}
			>
				{note ? note.text : d.savedHint}
			</div>
		),
	});
	return blocks;
}
