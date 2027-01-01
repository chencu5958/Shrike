// The settings tab: grouped switches, About and reset.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { BAD, BLUE_D, MUTED, OK, SET_ROW_H, rgba, WHITE } from "../../theme";
import { focusedId } from "../../app/focus";
import { snap, state } from "../../app/state";
import { settingGroups } from "../../model/data";
import { liveStyle } from "../live";
import type { Block } from "../block";
import { ActionButton, Chip, PageHeader } from "../chrome";

export function setBlocks(): Block[] {
	const blocks: Block[] = [];
	const d = dict();
	blocks.push({
		h: 100,
		node: (
			<PageHeader
				kicker={d.kickerSettings}
				title={d.titleSettings}
				badge={
					<div class="badge">
						<div class="badge-text">{d.appliesNow}</div>
					</div>
				}
			/>
		),
	});
	const fid = focusedId("set");
	for (const g of settingGroups()) {
		blocks.push({
			h: 58,
			node: (
				<div class="group-header">
					<div class="section-label">{g.title}</div>
					{g.beta ? <Chip text={d.beta} tone="warn" /> : null}
				</div>
			),
		});
		if (g.beta) {
			blocks.push({ h: 46, node: <div class="group-note">{d.betaNote}</div> });
		}
		const n = g.rows.length;
		const cardH = n * SET_ROW_H + (n - 1) + 6;
		const kids: any[] = [];
		g.rows.forEach((r, i) => {
			if (i > 0) kids.push(<div class="divider--inset" />);
			const on = snap.settings[r.key];
			const focused = fid === "set:" + r.key;
			kids.push(
				<div class={focused ? "set-row set-row--on" : "set-row"} style={liveStyle("row." + r.key)}>
					<div class="set-text">
						<div class="set-label">{r.label}</div>
						<div class="set-desc">{r.desc}</div>
					</div>
					<div
						class="switch"
						style={{
							backgroundColor: on ? BLUE_D : rgba(WHITE, 0.14),
							justifyContent: on ? "flex-end" : "flex-start",
						}}
					>
						<div class="switch-knob" />
					</div>
				</div>,
			);
		});
		blocks.push({
			h: cardH + 10,
			rows: g.rows.map((r, i) => ({ id: "set:" + r.key, top: i * (SET_ROW_H + 1) - 6, h: SET_ROW_H + 12 })),
			node: (
				<div class="block-pad">
					<div class="card card--list mb-10">{kids}</div>
				</div>
			),
		});
	}
	blocks.push({
		h: 126,
		focus: "about",
		node: (
			<div class="block-pad">
				<div class="about-row mb-22" style={liveStyle("row.about")}>
					<div class="set-text">
						<div class="set-label">{d.aboutTitle}</div>
						<div class="set-desc">{d.aboutSub}</div>
					</div>
					<div class="chevron">{">"}</div>
				</div>
			</div>
		),
	});
	blocks.push({
		h: 112,
		focus: "reset",
		node: (
			<div class="action-wrap">
				<ActionButton text={d.resetAll} style={liveStyle("action.reset")} />
			</div>
		),
	});
	const note = state.note && state.note.tab === "set" ? state.note : null;
	blocks.push({
		h: 64,
		node: (
			<div class="settings-note" style={{ color: note ? (note.ok ? OK : BAD) : MUTED }}>
				{note ? note.text : d.savedHint}
			</div>
		),
	});
	return blocks;
}
