// Units: one row per dispatched unit and the card that lists them.

import { h } from "@shrike/ui";
import { dict } from "../i18n";
import { LINE, MUTED, PAD, RADIUS, SURF, TEXT, WHITE } from "../theme";
import type { Unit } from "../model/types";
import { ROLE } from "../model/data";
import { Chip } from "./chrome";

export const UNIT_H = 88;

export function UnitRow(props: { u: Unit }) {
	const u = props.u;
	const r = ROLE[u.role];
	const enroute = u.status === "enroute";
	const pct = enroute && u.total > 0 ? Math.max(0, Math.min(1, 1 - u.eta / u.total)) : 0;
	const d = dict();
	let sub = d.idleSub;
	let right: any = <Chip text={d.idleChip} />;
	if (enroute) {
		sub = d.enrouteSub(u.dist);
		right = <div style={{ fontSize: 20, fontWeight: 700, color: "#9fd0ff" }}>{u.eta + " s"}</div>;
	} else if (u.status === "onscene") {
		sub = d.onsceneSub;
		right = <Chip text={d.onsceneChip} color="#6ee7ae" bg="rgba(56,217,138,0.14)" border="rgba(56,217,138,0.25)" />;
	} else if (u.status === "searching") {
		sub = d.searchingSub;
		right = <Chip text={d.searchingChip} color="#ffd27a" bg="rgba(255,194,75,0.14)" border="rgba(255,194,75,0.25)" />;
	} else if (u.status === "treating") {
		sub = d.treatingSub;
		right = <Chip text={d.treatingChip} color="#6ee7ae" bg="rgba(56,217,138,0.14)" border="rgba(56,217,138,0.25)" />;
	} else if (u.status === "fighting") {
		sub = d.fightingSub;
		right = <Chip text={d.fightingChip} color="#ffb36b" bg="rgba(232,102,42,0.16)" border="rgba(232,102,42,0.25)" />;
	} else if (u.status === "towing") {
		sub = d.towingSub;
		right = <Chip text={d.towingChip} color="#ffd27a" bg="rgba(255,194,75,0.14)" border="rgba(255,194,75,0.25)" />;
	}
	return (
		<div
			style={{
				height: UNIT_H,
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				gap: 16,
				paddingX: 20,
			}}
		>
			<div
				style={{
					width: 54,
					height: 54,
					borderRadius: 16,
					backgroundColor: r.color,
					display: "flex",
					flexDirection: "row",
					alignItems: "center",
					justifyContent: "center",
				}}
			>
				<div style={{ fontSize: 20, fontWeight: 700, color: WHITE }}>{r.label}</div>
			</div>
			<div style={{ flexGrow: 1, display: "flex", flexDirection: "column", gap: 4 }}>
				<div
					style={{
						display: "flex",
						flexDirection: "row",
						justifyContent: "space-between",
						alignItems: "center",
					}}
				>
					<div style={{ fontSize: 24, fontWeight: 700, color: TEXT }}>{u.name}</div>
					{right}
				</div>
				<div style={{ fontSize: 19, color: MUTED }}>{sub}</div>
				{enroute ? (
					<div
						style={{
							height: 6,
							borderRadius: 3,
							backgroundColor: "rgba(255,255,255,0.09)",
							marginTop: 2,
						}}
					>
						<div
							style={{
								width: Math.round(pct * 100) + "%",
								height: 6,
								borderRadius: 3,
								background: "linear-gradient(90deg, #3b8df0, #7cc0ff)",
							}}
						/>
					</div>
				) : null}
			</div>
		</div>
	);
}

export function ListCard(props: { units: Unit[] }) {
	const n = props.units.length;
	if (!n) {
		return (
			<div
				style={{
					height: 160,
					marginX: PAD,
					borderRadius: RADIUS,
					backgroundColor: SURF,
					borderWidth: 1,
					borderColor: LINE,
					display: "flex",
					flexDirection: "column",
					alignItems: "center",
					justifyContent: "center",
					gap: 6,
				}}
			>
				<div style={{ fontSize: 26, fontWeight: 700, color: TEXT }}>{dict().emptyTitle}</div>
				<div style={{ fontSize: 21, color: MUTED }}>{dict().emptySub}</div>
			</div>
		);
	}
	const kids: any[] = [];
	props.units.forEach((u, i) => {
		if (i > 0) kids.push(<div style={{ height: 1, backgroundColor: "rgba(255,255,255,0.06)", marginX: 20 }} />);
		kids.push(<UnitRow u={u} />);
	});
	return (
		<div
			style={{
				marginX: PAD,
				borderRadius: RADIUS,
				backgroundColor: SURF,
				borderWidth: 1,
				borderColor: LINE,
				paddingY: 2,
			}}
		>
			{kids}
		</div>
	);
}

export function listCardH(n: number): number {
	return n ? n * (UNIT_H + 1) + 6 : 160;
}
