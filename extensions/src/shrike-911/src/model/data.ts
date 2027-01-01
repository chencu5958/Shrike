// Static data of the app: roles, services, settings groups and the saved
// switches. Words come from the dictionary of the game's language.

import { dict } from "../i18n";
import type { Role, Scene, Service, SettingGroup, SettingRow, Tab } from "./types";


export const ROLE: Record<Role, { label: string; color: string }> = {
	patrol: { label: "P", color: "#2f6fed" },
	swat: { label: "S", color: "#7a5cff" },
	air: { label: "A", color: "#1fa9c9" },
	ems: { label: "E", color: "#1f9d63" },
	fire: { label: "F", color: "#e8662a" },
	k9: { label: "K9", color: "#9b6bff" },
	tow: { label: "TW", color: "#d99a2b" },
	boat: { label: "CG", color: "#1f7fb8" },
	tank: { label: "TK", color: "#6b7280" },
};

export function tierName(i: number): string {
	const d = dict();
	return d.tier[i] || d.tier[0];
}

// The 911 services: the stable part (keys, colours, units, ETAs) here, the
// words from the dictionary of the game's language.
export function services(): Service[] {
	const d = dict();
	return [
		{ key: "police", label: d.svcPolice, color: "#2f6fed", glyph: d.svcPoliceGlyph, desc: d.svcPoliceDesc, unit: "Patrol 1", eta: 18, role: "patrol" },
		{ key: "fire", label: d.svcFire, color: "#e8662a", glyph: d.svcFireGlyph, desc: d.svcFireDesc, unit: "Fire 1", eta: 24, role: "fire" },
		{ key: "ems", label: d.svcEms, color: "#1f9d63", glyph: d.svcEmsGlyph, desc: d.svcEmsDesc, unit: "EMS 1", eta: 21, role: "ems" },
	];
}

export function service(key: string): Service | null {
	return services().find((s) => s.key === key) || null;
}

type GroupTitle = "groupDispatch" | "groupBehavior" | "groupAuto" | "groupExperimental";

// The settings groups: the row keys, defaults and which dictionary title
// names each group (labels and descriptions come from the dictionary).
export const SETTINGS: { title: GroupTitle; beta?: boolean; rows: { key: string; def: boolean }[] }[] = [
	{
		title: "groupDispatch",
		rows: [
			{ key: "wanted", def: true },
			{ key: "assault", def: true },
			{ key: "exempt", def: true },
			{ key: "bystander", def: true },
		],
	},
	{
		title: "groupBehavior",
		rows: [
			{ key: "kneel", def: true },
			{ key: "hose", def: true },
			{ key: "cannon", def: true },
			{ key: "k9", def: true },
			{ key: "tow", def: true },
			{ key: "tow_fixed", def: true },
		],
	},
	{
		title: "groupAuto",
		rows: [
			{ key: "auto_ems", def: true },
			{ key: "auto_fire", def: true },
		],
	},
	{
		title: "groupExperimental",
		beta: true,
		rows: [
			{ key: "coast_guard", def: true },
			{ key: "tank", def: false },
			{ key: "john_wick", def: false },
		],
	},
];

export function settingGroups(): SettingGroup[] {
	const d = dict();
	return SETTINGS.map((g) => ({
		title: d[g.title],
		beta: g.beta,
		rows: g.rows.map((r) => {
			const t = d.rows[r.key] || { label: r.key, desc: "" };
			return { key: r.key, label: t.label, desc: t.desc, def: r.def };
		}),
	}));
}

export function defaults(): Record<string, boolean> {
	const out: Record<string, boolean> = {};
	for (const g of SETTINGS) for (const r of g.rows) out[r.key] = r.def;
	return out;
}

/** Key of the saved switches in `shrike.storage.plain`. */
export const STORE_KEY = "settings";

/** The saved switches over the defaults (unknown keys are ignored). */
export function loadSettings(): Record<string, boolean> {
	const out = defaults();
	const saved = shrike.storage.plain.get(STORE_KEY) as Record<string, unknown> | null;
	if (saved && typeof saved === "object") {
		for (const key of Object.keys(out)) {
			if (typeof saved[key] === "boolean") out[key] = saved[key] as boolean;
		}
	}
	return out;
}

export function allRows(): SettingRow[] {
	const out: SettingRow[] = [];
	for (const g of settingGroups()) for (const r of g.rows) out.push(r);
	return out;
}

export function tabs(): { id: Tab; label: string }[] {
	const d = dict();
	return [
		{ id: "resp", label: d.tabResp },
		{ id: "call", label: d.tabCall },
		{ id: "set", label: d.tabSet },
	];
}

export function sceneName(sc: Scene): string {
	const d = dict();
	return sc.id === "wp" ? d.sceneWpName : d.sceneSelfName;
}

export function sceneSub(sc: Scene): string {
	const d = dict();
	return sc.id === "wp" ? d.sceneWpSub : d.sceneSelfSub;
}
