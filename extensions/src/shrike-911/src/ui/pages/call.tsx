// The call tab: dial 911, pick a service, see the unit on its way.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { DIM, LINE, MUTED, PAD, RADIUS, SURF, SURF2, TEXT, WHITE } from "../../theme";
import { focusedId } from "../../app/focus";
import { sentUnit, snap, state } from "../../app/state";
import { service, services } from "../../model/data";
import type { Unit } from "../../model/types";
import { focusGlow } from "../anim";
import type { Block } from "../block";
import { ActionButton, PageHeader } from "../chrome";
import { UnitRow } from "../units";

export function callBlocks(w: number): Block[] {
	const c = snap.call;
	const d = dict();
	const fid = focusedId("call");
	const glow = focusGlow(fid);
	const blocks: Block[] = [];
	if (state.ring > 0) {
		// Ringing: 911 was dialled, the operator has not picked up yet.
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerEmergency} title={d.titleCall} /> });
		blocks.push({
			h: 460,
			node: (
				<div style={{ height: 460, display: "flex", flexDirection: "column", alignItems: "center", paddingTop: 26 }}>
					<div
						style={{
							width: 250,
							height: 250,
							borderRadius: 999,
							background: "linear-gradient(180deg, #5fb6ff, #2a7fe0)",
							display: "flex",
							flexDirection: "row",
							alignItems: "center",
							justifyContent: "center",
						}}
					>
						<div style={{ fontSize: 78, fontWeight: 700, color: WHITE }}>911</div>
					</div>
					<div style={{ fontSize: 34, fontWeight: 700, color: TEXT, marginTop: 40 }}>{d.calling}</div>
					<div style={{ fontSize: 21, color: MUTED, marginTop: 8 }}>{d.ringingSub}</div>
				</div>
			),
		});
		return blocks;
	}
	if (c.state === "idle") {
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerEmergency} title={d.titleCall} /> });
		const onDial = fid === "dial";
		blocks.push({
			h: 460,
			focus: "dial",
			node: (
				<div style={{ height: 460, display: "flex", flexDirection: "column", alignItems: "center", paddingTop: 26 }}>
					<div
						style={{
							width: 250,
							height: 250,
							borderRadius: 999,
							background: "linear-gradient(180deg, #5fb6ff, #2a7fe0)",
							borderWidth: onDial ? 5 : 0,
							borderColor: "rgba(255,255,255," + (onDial ? glow : 1).toFixed(3) + ")",
							display: "flex",
							flexDirection: "row",
							alignItems: "center",
							justifyContent: "center",
						}}
					>
						<div style={{ fontSize: 78, fontWeight: 700, color: WHITE }}>911</div>
					</div>
					<div style={{ fontSize: 34, fontWeight: 700, color: TEXT, marginTop: 40 }}>{d.emergencyCall}</div>
					<div style={{ fontSize: 21, color: MUTED, marginTop: 8 }}>{d.tapToDial}</div>
				</div>
			),
		});
		blocks.push({
			h: 130,
			node: (
				<div style={{ height: 130, paddingX: PAD }}>
					<div
						style={{
							height: 116,
							borderRadius: RADIUS,
							padding: 24,
							backgroundColor: SURF,
							borderWidth: 1,
							borderColor: LINE,
							display: "flex",
							flexDirection: "column",
						}}
					>
						<div style={{ fontSize: 21, color: MUTED, lineHeight: 1.5 }}>
							{d.callTip}
						</div>
					</div>
				</div>
			),
		});
		return blocks;
	}
	if (c.state === "menu") {
		blocks.push({ h: 100, node: <PageHeader kicker={d.kickerConnected} title={d.titleConnected} /> });
		blocks.push({
			h: 52,
			node: (
				<div style={{ height: 52, paddingX: PAD, fontSize: 21, color: MUTED }}>{d.chooseService}</div>
			),
		});
		for (const s of services()) {
			const on = fid === "svc:" + s.key;
			blocks.push({
				h: 130,
				focus: "svc:" + s.key,
				node: (
					<div style={{ height: 130, paddingX: PAD }}>
						<div
							style={{
								height: 118,
								borderRadius: 28,
								backgroundColor: on ? "rgba(77,163,255," + (0.07 * glow).toFixed(3) + ")" : SURF,
								borderWidth: on ? 2 : 1,
								borderColor: on ? "rgba(77,163,255," + glow.toFixed(3) + ")" : LINE,
								display: "flex",
								flexDirection: "row",
								alignItems: "center",
								gap: 18,
								paddingX: 22,
							}}
						>
							<div
								style={{
									width: 76,
									height: 76,
									borderRadius: 22,
									backgroundColor: s.color,
									display: "flex",
									flexDirection: "row",
									alignItems: "center",
									justifyContent: "center",
								}}
							>
								<div style={{ fontSize: 32, fontWeight: 700, color: WHITE }}>{s.glyph}</div>
							</div>
							<div style={{ flexGrow: 1, display: "flex", flexDirection: "column" }}>
								<div style={{ fontSize: 28, fontWeight: 700, color: TEXT }}>{s.label}</div>
								<div style={{ fontSize: 21, color: MUTED }}>{s.desc}</div>
							</div>
							<div style={{ fontSize: 28, fontWeight: 700, color: DIM }}>{">"}</div>
						</div>
					</div>
				),
			});
		}
		const onHang = fid === "hangup";
		blocks.push({
			h: 112,
			focus: "hangup",
			node: (
				<div style={{ height: 112, paddingX: PAD }}>
					<ActionButton text={d.hangUp} focused={onHang} glow={glow} />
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
			<div style={{ height: 440, display: "flex", flexDirection: "column", alignItems: "center", paddingTop: 6 }}>
				<div
					style={{
						width: 112,
						height: 112,
						borderRadius: 999,
						backgroundColor: "rgba(56,217,138,0.14)",
						borderWidth: 2,
						borderColor: "rgba(56,217,138,0.5)",
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
						justifyContent: "center",
					}}
				>
					<div style={{ fontSize: 52, fontWeight: 700, color: "#6ee7ae" }}>{"√"}</div>
				</div>
				<div style={{ fontSize: 34, fontWeight: 700, color: TEXT, marginTop: 26 }}>{d.onTheWay(v.label)}</div>
				<div style={{ fontSize: 22, color: MUTED, marginTop: 6 }}>
					{u ? (arrived ? d.arrived : d.eta(u.name, u.eta)) : ""}
				</div>
				{u ? (
					<div
						style={{
							width: w - PAD * 2,
							marginTop: 30,
							borderRadius: RADIUS,
							backgroundColor: SURF,
							borderWidth: 1,
							borderColor: LINE,
							paddingY: 2,
						}}
					>
						<UnitRow u={u} />
					</div>
				) : null}
			</div>
		),
	});
	const onEnd = fid === "endcall";
	blocks.push({
		h: 112,
		focus: "endcall",
		node: (
			<div style={{ height: 112, paddingX: PAD }}>
				<ActionButton text={d.endCall} focused={onEnd} glow={glow} />
			</div>
		),
	});
	return blocks;
}
