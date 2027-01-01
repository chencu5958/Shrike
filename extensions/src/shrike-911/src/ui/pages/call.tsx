// The call tab: dial 911, pick a service, see the unit on its way.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { focusedId } from "../../app/focus";
import { sentUnit, snap, state } from "../../app/state";
import { service, services } from "../../model/data";
import { liveStyle } from "../live";
import type { Block } from "../block";
import { ActionButton, PageHeader } from "../chrome";
import { UnitRow } from "../units";

export function callBlocks(): Block[] {
	const c = snap.call;
	const d = dict();
	const fid = focusedId("call");
	const blocks: Block[] = [];
	if (state.ring > 0) {
		// Ringing: 911 was dialled, the operator has not picked up yet.
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerEmergency} title={d.titleCall} /> });
		blocks.push({
			h: 460,
			node: (
				<div class="call-hero">
					<div class="dial-button">
						<div class="dial-button-text">911</div>
					</div>
					<div class="call-title">{d.calling}</div>
					<div class="call-sub">{d.ringingSub}</div>
				</div>
			),
		});
		return blocks;
	}
	if (c.state === "idle") {
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerEmergency} title={d.titleCall} /> });
			blocks.push({
			h: 460,
			focus: "dial",
			node: (
				<div class="call-hero">
					<div class="dial-button" style={liveStyle("dial")}>
						<div class="dial-button-text">911</div>
					</div>
					<div class="call-title">{d.emergencyCall}</div>
					<div class="call-sub">{d.tapToDial}</div>
				</div>
			),
		});
		blocks.push({
			h: 130,
			node: (
				<div class="block-pad">
					<div class="call-tip mb-14">
						<div class="call-tip-text">{d.callTip}</div>
					</div>
				</div>
			),
		});
		return blocks;
	}
	if (c.state === "menu") {
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerConnected} title={d.titleConnected} /> });
		blocks.push({ h: 52, node: <div class="call-ask">{d.chooseService}</div> });
		for (const s of services()) {
			const on = fid === "svc:" + s.key;
			blocks.push({
				h: 130,
				focus: "svc:" + s.key,
				node: (
					<div class="block-pad">
						<div class="svc-card mb-12" style={liveStyle("svc." + s.key)}>
							<div class="svc-icon" style={{ backgroundColor: s.color }}>
								<div class="svc-glyph">{s.glyph}</div>
							</div>
							<div class="svc-text">
								<div class="svc-label">{s.label}</div>
								<div class="svc-desc">{s.desc}</div>
							</div>
							<div class="chevron">{">"}</div>
						</div>
					</div>
				),
			});
		}
		blocks.push({
			h: 112,
			focus: "hangup",
			node: (
				<div class="action-wrap">
					<ActionButton text={d.hangUp} style={liveStyle("action.hangup")} />
				</div>
			),
		});
		return blocks;
	}
	const v = service(c.service || "") || services()[0];
	const u = sentUnit();
	const arrived = !!u && u.status === "onscene";
	blocks.push({ h: 100, node: <PageHeader kicker={d.kickerSent} title={d.titleSent} /> });
	blocks.push({
		h: 440,
		node: (
			<div class="call-hero call-hero--sent">
				<div class="sent-badge">
					<div class="sent-badge-text">{"√"}</div>
				</div>
				<div class="call-title call-title--sent">{d.onTheWay(v.label)}</div>
				<div class="call-sub call-sub--sent">
					{u ? (arrived ? d.arrived : d.eta(u.name, u.eta)) : ""}
				</div>
				{u ? (
					<div class="sent-unit">
						<div class="card card--list">
							<UnitRow u={u} />
						</div>
					</div>
				) : null}
			</div>
		),
	});
	blocks.push({
		h: 112,
		focus: "endcall",
		node: (
			<div class="action-wrap">
				<ActionButton text={d.endCall} style={liveStyle("action.endcall")} />
			</div>
		),
	});
	return blocks;
}
