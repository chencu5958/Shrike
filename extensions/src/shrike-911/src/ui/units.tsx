// Units: one row per dispatched unit and the card that lists them.

import { h } from "@shrike/ui";
import { dict } from "../i18n";
import type { Unit } from "../model/types";
import { ROLE } from "../model/data";
import { Chip } from "./chrome";

export const UNIT_H = 88;
/** Height of the empty list card (also used by `listCardH`). */
const EMPTY_H = 160;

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
		right = <div class="unit-eta">{u.eta + " s"}</div>;
	} else if (u.status === "onscene") {
		sub = d.onsceneSub;
		right = <Chip text={d.onsceneChip} tone="ok" />;
	} else if (u.status === "searching") {
		sub = d.searchingSub;
		right = <Chip text={d.searchingChip} tone="warn" />;
	} else if (u.status === "treating") {
		sub = d.treatingSub;
		right = <Chip text={d.treatingChip} tone="ok" />;
	} else if (u.status === "fighting") {
		sub = d.fightingSub;
		right = <Chip text={d.fightingChip} tone="fire" />;
	} else if (u.status === "towing") {
		sub = d.towingSub;
		right = <Chip text={d.towingChip} tone="warn" />;
	}
	return (
		<div class="unit-row" style={{ height: UNIT_H }}>
			<div class="unit-badge" style={{ backgroundColor: r.color }}>
				<div class="unit-badge-text">{r.label}</div>
			</div>
			<div class="unit-main">
				<div class="unit-top">
					<div class="unit-name">{u.name}</div>
					{right}
				</div>
				<div class="unit-sub">{sub}</div>
				{enroute ? (
					<div class="unit-bar">
						<div class="unit-bar-fill" style={{ width: Math.round(pct * 100) + "%" }} />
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
			<div class="list-empty" style={{ height: EMPTY_H }}>
				<div class="list-empty-title">{dict().emptyTitle}</div>
				<div class="list-empty-sub">{dict().emptySub}</div>
			</div>
		);
	}
	const kids: any[] = [];
	props.units.forEach((u, i) => {
		if (i > 0) kids.push(<div class="divider" />);
		kids.push(<UnitRow u={u} />);
	});
	return <div class="list-card">{kids}</div>;
}

export function listCardH(n: number): number {
	return n ? n * (UNIT_H + 1) + 6 : EMPTY_H;
}
