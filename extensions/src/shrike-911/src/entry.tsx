/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike 911 - the Shrike emergency-response app on the phone display
// (690 x 1206), TSX + the Kestrel UI Engine UI kit.
//
// Three tabs (ported from the design prototype):
//   响应  response scenes: the current scene (tier blocks, chips), its units
//         with ETA bars, and the dispatch buttons (self / map waypoint)
//   呼叫  the 911 call: dial -> service picker -> sent (unit on the way)
//   设置  grouped switches (出警 / 单位行为 / 自动化 / 实验性), About sheet, reset
//
// The dispatch core is the SRK module `shrike.srk["shrike-911"]`
// (`modules/shrike-911/`): the response scenes, units, ETA countdowns, the
// call state machine and the switch set live in that native module, written
// from scratch for Shrike-NextGen. Without the module (browser preview, dev,
// a package that does not ship it) the app runs the same model as a mock kept
// in this file. The switches are saved with `shrike.storage.plain` (a
// readable JSON file per extension) and handed to the core on start. Every
// action confirms itself with a toast (shrike.toast) and the call state is
// published on the app bus as `shrike.911.call` (readable from VISE:
// `shrike.*` is on the whitelist).
//
// The app ships official Chinese and English strings (`i18n.ts`): the game's
// language (`shrike.game.language()`) picks the dictionary, Chinese for any
// "zh*" tag and English otherwise.
//
// Keys (the app takes the phone's navigation keys; Backspace is bound to
// "back"): up / down move the focus, accept activates the focused row,
// left / right switch tab (on the scene switcher of 响应: change scene),
// Backspace closes the sheet, ends the call or leaves the app.
import { h, render, ScrollBox, TabBar as KitTabBar } from "@shrike/ui";
import { dict, lang, refreshLang } from "./i18n";

const ID = "shrike-911";
const LABEL = "Shrike 911";

shrike.log("shrike 911 extension loaded (TypeScript)");
shrike.log("shrike 911: language " + lang() + " (game " + shrike.game.language() + ")");

// ---------------------------------------------------------------------------
// Palette and metrics (display pixels)
// ---------------------------------------------------------------------------

const BG = "#060a11";
const TEXT = "#eaf1fb";
const MUTED = "#8794ab";
const DIM = "#5c6880";
const BLUE = "#4da3ff";
const BLUE_D = "#2f8ef0";
const GOLD = "#ffc24b";
const GREEN = "#38d98a";
const LINE = "rgba(255,255,255,0.085)";
const SURF = "rgba(255,255,255,0.055)";
const SURF2 = "rgba(255,255,255,0.09)";
const CLEAR = "rgba(0,0,0,0)";
const WHITE = "#ffffff";

const STATUS_H = 52;
const HINT_H = 34;
const TABS_H = 96;
const PAD = 28;
const RADIUS = 34;

// The prototype was drawn for a 390 x 682 phone screen; the display is
// 690 x 1206, so every length is scaled by 690 / 390.
function px(n: number): number {
	return Math.round(n * 1.769);
}

// ---------------------------------------------------------------------------
// Data (mock)
// ---------------------------------------------------------------------------

type Tab = "resp" | "call" | "set";
type Role = "patrol" | "swat" | "air" | "ems" | "fire" | "k9" | "tow" | "boat" | "tank";
type UnitStatus = "enroute" | "onscene" | "searching" | "idle" | "treating" | "fighting" | "towing";
type CallState = "idle" | "menu" | "sent";

interface Unit {
	id: string;
	role: Role;
	name: string;
	status: UnitStatus;
	eta: number;
	total: number;
	dist: number;
}

interface Scene {
	id: string;
	waypoint: boolean;
	tier: number;
	shooters: number;
	evading: number;
	quiet: number;
	water: boolean;
	fire: number;
	injured: number;
	blocked: number;
	assault: boolean;
	units: Unit[];
}

interface Note {
	text: string;
	ok: boolean;
	tab: Tab;
}

interface Service {
	key: string;
	label: string;
	color: string;
	glyph: string;
	desc: string;
	unit: string;
	eta: number;
	role: Role;
}

interface SettingRow {
	key: string;
	label: string;
	desc: string;
	def: boolean;
}

interface SettingGroup {
	title: string;
	beta?: boolean;
	rows: SettingRow[];
}

const ROLE: Record<Role, { label: string; color: string }> = {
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

function tierName(i: number): string {
	const d = dict();
	return d.tier[i] || d.tier[0];
}

// The 911 services: the stable part (keys, colours, units, ETAs) here, the
// words from the dictionary of the game's language.
function services(): Service[] {
	const d = dict();
	return [
		{ key: "police", label: d.svcPolice, color: "#2f6fed", glyph: d.svcPoliceGlyph, desc: d.svcPoliceDesc, unit: "Patrol 12", eta: 18, role: "patrol" },
		{ key: "fire", label: d.svcFire, color: "#e8662a", glyph: d.svcFireGlyph, desc: d.svcFireDesc, unit: "Fire 2", eta: 24, role: "fire" },
		{ key: "ems", label: d.svcEms, color: "#1f9d63", glyph: d.svcEmsGlyph, desc: d.svcEmsDesc, unit: "EMS 5", eta: 21, role: "ems" },
	];
}

function service(key: string): Service | null {
	return services().find((s) => s.key === key) || null;
}

type GroupTitle = "groupDispatch" | "groupBehavior" | "groupAuto" | "groupExperimental";

// The settings groups: the row keys, defaults and which dictionary title
// names each group (labels and descriptions come from the dictionary).
const SETTINGS: { title: GroupTitle; beta?: boolean; rows: { key: string; def: boolean }[] }[] = [
	{
		title: "groupDispatch",
		rows: [
			{ key: "wanted", def: true },
			{ key: "assault", def: false },
			{ key: "exempt", def: true },
			{ key: "bystander", def: true },
		],
	},
	{
		title: "groupBehavior",
		rows: [
			{ key: "kneel", def: true },
			{ key: "hose", def: true },
			{ key: "cannon", def: false },
			{ key: "k9", def: true },
			{ key: "tow", def: true },
			{ key: "tow_fixed", def: false },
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
			{ key: "coast_guard", def: false },
			{ key: "tank", def: false },
			{ key: "john_wick", def: false },
		],
	},
];

function settingGroups(): SettingGroup[] {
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

function defaults(): Record<string, boolean> {
	const out: Record<string, boolean> = {};
	for (const g of SETTINGS) for (const r of g.rows) out[r.key] = r.def;
	return out;
}

/** Key of the saved switches in `shrike.storage.plain`. */
const STORE_KEY = "settings";

/** The saved switches over the defaults (unknown keys are ignored). */
function loadSettings(): Record<string, boolean> {
	const out = defaults();
	const saved = shrike.storage.plain.get(STORE_KEY) as Record<string, unknown> | null;
	if (saved && typeof saved === "object") {
		for (const key of Object.keys(out)) {
			if (typeof saved[key] === "boolean") out[key] = saved[key] as boolean;
		}
	}
	return out;
}

function allRows(): SettingRow[] {
	const out: SettingRow[] = [];
	for (const g of settingGroups()) for (const r of g.rows) out.push(r);
	return out;
}

function tabs(): { id: Tab; label: string }[] {
	const d = dict();
	return [
		{ id: "resp", label: d.tabResp },
		{ id: "call", label: d.tabCall },
		{ id: "set", label: d.tabSet },
	];
}

function sceneName(sc: Scene): string {
	const d = dict();
	return sc.id === "wp" ? d.sceneWpName : d.sceneSelfName;
}

function sceneSub(sc: Scene): string {
	const d = dict();
	return sc.id === "wp" ? d.sceneWpSub : d.sceneSelfSub;
}

type Call = { state: CallState; service?: string; unit?: string };

/** One state snapshot: what the dispatch core answers. */
interface Snapshot {
	wanted: number;
	call: Call;
	scenes: Scene[];
	settings: Record<string, boolean>;
}

// ---------------------------------------------------------------------------
// The dispatch core: the SRK module `shrike.srk["shrike-911"]` when the
// package ships it, otherwise a mock of the same model kept right here (the
// browser preview, dev, or a package without the module). Both answer the
// same calls and the same snapshot shape; every call returns the new state.
// ---------------------------------------------------------------------------

interface CoreApi {
	state(): Snapshot;
	dial(): Snapshot;
	choose(service: string): Snapshot;
	hangup(): Snapshot;
	dispatch(target: string): Snapshot;
	set(key: string, on: boolean): Snapshot;
	reset(): Snapshot;
	advance(seconds: number): Snapshot;
	report(kind: string, target: string): Snapshot;
}

/** The mock: the same model as the module, in TypeScript. */
function mockCore(initial: Record<string, boolean>): CoreApi {
	let settings = initial;
	const scenes: Scene[] = [
		{
			id: "self",
			waypoint: false,
			tier: 3,
			shooters: 1,
			evading: 0,
			quiet: 0,
			water: false,
			fire: 0,
			injured: 0,
			blocked: 0,
			assault: false,
			units: [
				{ id: "u1", role: "patrol", name: "Patrol 12", status: "enroute", eta: 14, total: 24, dist: 240 },
				{ id: "u2", role: "swat", name: "SWAT 2", status: "onscene", eta: 0, total: 0, dist: 0 },
				{ id: "u3", role: "air", name: "Air 1", status: "searching", eta: 0, total: 0, dist: 0 },
				{ id: "u4", role: "ems", name: "EMS 3", status: "onscene", eta: 0, total: 0, dist: 0 },
			],
		},
		{
			id: "wp",
			waypoint: true,
			tier: 1,
			shooters: 0,
			evading: 0,
			quiet: 0,
			water: false,
			fire: 0,
			injured: 0,
			blocked: 0,
			assault: false,
			units: [{ id: "u5", role: "patrol", name: "Patrol 7", status: "enroute", eta: 22, total: 26, dist: 240 }],
		},
	];
	const call: Call = { state: "idle" };
	let nextId = 10;
	let patrolN = 13;
	let swatN = 3;
	let airN = 2;
	let fireN = 3;
	let emsN = 6;
	let k9N = 1;
	let towN = 1;
	let boatN = 1;
	let tankN = 1;
	let wanted = 0;
	let acc = 0;
	// The work timers (medics, firefighters, tow): one per scene, not in the snapshot.
	const timers: Record<string, { treat: number; fire: number; hook: number }> = {
		self: { treat: 0, fire: 0, hook: 0 },
		wp: { treat: 0, fire: 0, hook: 0 },
	};
	const snap = (): Snapshot => JSON.parse(JSON.stringify({ wanted, call, scenes, settings }));
	// The same tier rules as the module: 0 standby, 1 routine, 2 reinforcing
	// (suspects fleeing), 3 armed standoff, 4 heavy escalation; the caller's
	// scene is at least as high as the wanted level calls for (up to 4).
	const tierOf = (sc: Scene): number => {
		const base = sc.shooters >= 2 ? 4 : sc.shooters === 1 ? 3 : sc.evading > 0 ? 2 : sc.units.length > 0 ? 1 : 0;
		return sc.waypoint ? base : Math.max(base, Math.min(wanted, 4));
	};
	const refresh = (): void => {
		for (const sc of scenes) sc.tier = tierOf(sc);
	};
	const has = (sc: Scene, role: string): boolean => sc.units.some((u) => u.role === role);
	const send = (sc: Scene, role: string): void => {
		// A patrol sent to a water scene becomes a coast guard boat.
		if (role === "patrol" && sc.water && settings.coast_guard) role = "boat";
		let name: string;
		let eta: number;
		let total: number;
		if (role === "patrol") {
			name = "Patrol " + patrolN++;
			eta = 16;
			total = 22;
		} else if (role === "swat") {
			name = "SWAT " + swatN++;
			eta = 12;
			total = 18;
		} else if (role === "air") {
			name = "Air " + airN++;
			eta = 8;
			total = 12;
		} else if (role === "fire") {
			name = "Fire " + fireN++;
			eta = 18;
			total = 24;
		} else if (role === "ems") {
			name = "EMS " + emsN++;
			eta = 15;
			total = 21;
		} else if (role === "k9") {
			name = "K9 " + k9N++;
			eta = 14;
			total = 20;
		} else if (role === "tow") {
			name = "Tow " + towN++;
			eta = 20;
			total = 26;
		} else if (role === "boat") {
			name = "Coast Guard " + boatN++;
			eta = 26;
			total = 32;
		} else {
			name = "Tank " + tankN++;
			eta = 24;
			total = 30;
		}
		sc.units.push({ id: "u" + nextId++, role: role as Role, name, status: "enroute", eta, total, dist: 240 });
	};
	const escalate = (sc: Scene): void => {
		if (sc.water && settings.coast_guard && !has(sc, "boat")) send(sc, "boat");
		if (sc.blocked > 0 && settings.tow && !has(sc, "tow")) send(sc, "tow");
		if (sc.fire > 0 && settings.auto_fire && !has(sc, "fire")) send(sc, "fire");
		if (sc.injured > 0 && settings.auto_ems && !has(sc, "ems")) send(sc, "ems");
		if (sc.tier >= 3 && !has(sc, "swat")) {
			send(sc, "swat");
			if (settings.k9) send(sc, "k9");
		}
		if (sc.tier >= 4 && !settings.john_wick && !has(sc, "air")) send(sc, "air");
		if (!sc.waypoint && wanted >= 5 && !settings.john_wick && settings.tank && !has(sc, "tank")) send(sc, "tank");
	};
	const respondWanted = (): void => {
		if (!settings.wanted || wanted === 0) return;
		const sc = scenes.find((s) => !s.waypoint);
		if (!sc) return;
		const police = sc.units.some((u) => u.role === "patrol" || u.role === "swat" || u.role === "air" || u.role === "k9" || u.role === "tank");
		if (!police) send(sc, "patrol");
		if (sc.shooters > 0 && sc.evading <= 0) sc.evading = 20;
	};
	const reevaluate = (): void => {
		refresh();
		for (const sc of scenes) escalate(sc);
		respondWanted();
	};
	const step = (): void => {
		let resolvedSelf = false;
		for (const sc of scenes) {
			const t = timers[sc.id] || (timers[sc.id] = { treat: 0, fire: 0, hook: 0 });
			for (const u of sc.units) {
				if (u.status !== "enroute") continue;
				u.eta -= 1;
				if (u.eta <= 0) {
					u.eta = 0;
					u.status = "onscene";
					// Waypoint assault: the arriving unit advances with weapons drawn.
					if (sc.waypoint && settings.assault) {
						sc.assault = true;
						if (sc.shooters > 0) sc.shooters -= 1;
					}
				}
			}
			if (sc.evading > 0) sc.evading -= 1;
			// Medics: kneeling beside the injured (kneel on) or standing.
			if (sc.injured > 0) {
				let working = false;
				for (const u of sc.units) {
					if (u.role !== "ems") continue;
					if (u.status === "onscene" && settings.kneel) u.status = "treating";
					if (u.status === "treating") working = true;
				}
				if (working) {
					t.treat += 1;
					if (t.treat >= 8) {
						t.treat = 0;
						sc.injured -= 1;
						if (sc.injured === 0) for (const u of sc.units) if (u.status === "treating") u.status = "onscene";
					}
				} else {
					t.treat = 0;
				}
			} else {
				t.treat = 0;
				for (const u of sc.units) if (u.status === "treating") u.status = "onscene";
			}
			// Firefighters: hoses and/or the truck's water cannon.
			if (sc.fire > 0) {
				let crew = 0;
				for (const u of sc.units) {
					if (u.role !== "fire") continue;
					if (u.status === "onscene" && (settings.hose || settings.cannon)) u.status = "fighting";
					if (u.status === "fighting") crew += 1;
				}
				const rate = (settings.hose ? 1 : 0) + (settings.cannon ? 1 : 0);
				if (crew > 0 && rate > 0) {
					t.fire += 1;
					if (t.fire >= 6) {
						t.fire = 0;
						sc.fire = Math.max(0, sc.fire - rate);
						if (sc.fire === 0) for (const u of sc.units) if (u.status === "fighting") u.status = "onscene";
					}
				} else {
					t.fire = 0;
				}
			} else {
				t.fire = 0;
				for (const u of sc.units) if (u.status === "fighting") u.status = "onscene";
			}
			// Tow truck: hooks a blocking vehicle once the scene is safe;
			// force tow drags it away even when the hook fails.
			if (sc.blocked > 0) {
				let tow = 0;
				for (const u of sc.units) {
					if (u.role !== "tow") continue;
					if (u.status === "onscene") u.status = "towing";
					if (u.status === "towing") tow += 1;
				}
				if (tow > 0) {
					const hot = sc.shooters > 0 || sc.evading > 0;
					if (hot) {
						if (settings.tow_fixed) sc.blocked -= 1;
						else t.hook = 0;
					} else {
						t.hook += 1;
						if (t.hook >= 5) {
							t.hook = 0;
							sc.blocked -= 1;
						}
					}
				} else {
					t.hook = 0;
				}
			} else {
				t.hook = 0;
				for (const u of sc.units) if (u.status === "towing") u.status = "onscene";
			}
			// Quiet scene with units on site: the response ends after 10 s.
			const quietNow =
				sc.shooters === 0 &&
				sc.evading <= 0 &&
				sc.fire === 0 &&
				sc.injured === 0 &&
				sc.blocked === 0 &&
				sc.units.some((u) => u.status === "onscene");
			if (quietNow) {
				sc.quiet += 1;
				if (sc.quiet >= 10) {
					sc.quiet = 0;
					sc.units.length = 0;
					sc.assault = false;
					sc.water = false;
					if (!sc.waypoint) resolvedSelf = true;
				}
			} else if (sc.quiet > 0) {
				sc.quiet = 0;
			}
		}
		if (resolvedSelf && wanted > 0) wanted = 0;
		reevaluate();
	};
	return {
		state: snap,
		dial() {
			if (call.state === "idle") {
				call.state = "menu";
				call.service = undefined;
				call.unit = undefined;
			}
			return snap();
		},
		choose(key) {
			const v = service(key);
			if (call.state === "menu" && v) {
				let unit: Unit;
				if (v.role === "patrol" && scenes[0].water && settings.coast_guard) {
					send(scenes[0], "boat");
					unit = scenes[0].units[scenes[0].units.length - 1];
				} else {
					unit = { id: "u" + nextId++, role: v.role, name: v.unit, status: "enroute", eta: v.eta, total: v.eta + 6, dist: 240 };
					scenes[0].units.push(unit);
				}
				call.state = "sent";
				call.service = key;
				call.unit = unit.id;
				reevaluate();
			}
			return snap();
		},
		hangup() {
			call.state = "idle";
			call.service = undefined;
			call.unit = undefined;
			return snap();
		},
		dispatch(target) {
			const sc = target === "wp" ? scenes.find((s) => s.waypoint) : scenes[0];
			if (!sc) return snap();
			send(sc, "patrol");
			// Suspects on an armed scene flee for 20 s once units are dispatched.
			if (sc.shooters > 0 && sc.evading <= 0) sc.evading = 20;
			reevaluate();
			return snap();
		},
		set(key, on) {
			if (key in settings && settings[key] !== on) {
				settings[key] = on;
				reevaluate();
			}
			return snap();
		},
		reset() {
			settings = defaults();
			reevaluate();
			return snap();
		},
		advance(seconds) {
			if (!(seconds > 0)) return snap();
			acc += Math.min(seconds, 10);
			while (acc >= 1 - 1e-9) {
				acc = Math.max(0, acc - 1);
				step();
			}
			return snap();
		},
		report(kind, target) {
			const sc = target === "wp" ? scenes.find((s) => s.waypoint) : scenes[0];
			if (!sc) return snap();
			if (kind === "shots") sc.shooters += 1;
			else if (kind === "fire") {
				if (sc.fire < 3) sc.fire += 1;
			} else if (kind === "injury") sc.injured += 1;
			else if (kind === "bystander") {
				if (settings.bystander) send(sc, "patrol");
			} else if (kind === "assault") {
				if (settings.wanted && wanted < 5) wanted += 1;
			} else if (kind === "crash") {
				if (!settings.exempt && settings.bystander) send(sc, "patrol");
			} else if (kind === "water") sc.water = true;
			else if (kind === "blocked") sc.blocked += 1;
			else if (kind === "cleared") {
				sc.shooters = 0;
				sc.evading = 0;
			} else return snap();
			reevaluate();
			return snap();
		},
	};
}

/** The SRK module: each call is the module's function, the reply the new state. */
function moduleCore(mod: { [fn: string]: (...args: any[]) => any }, saved: Record<string, boolean>): CoreApi {
	for (const key of Object.keys(saved)) mod.set(key, saved[key]);
	const call = (fn: string, ...args: any[]): Snapshot => mod[fn](...args) as Snapshot;
	return {
		state: () => call("state"),
		dial: () => call("dial"),
		choose: (key) => call("choose", key),
		hangup: () => call("hangup"),
		dispatch: (target) => call("dispatch", target),
		set: (key, on) => call("set", key, on),
		reset: () => call("reset"),
		advance: (seconds) => call("advance", seconds),
		report: (kind, target) => call("report", kind, target),
	};
}

const srkModule = (shrike.srk as Record<string, any>)["shrike-911"];
const core: CoreApi =
	srkModule && typeof srkModule.state === "function" ? moduleCore(srkModule, loadSettings()) : mockCore(loadSettings());
shrike.log("shrike 911: dispatch core = " + (srkModule ? "SRK module shrike-911" : "mock (no SRK module)"));

const state = {
	tab: "resp" as Tab,
	scene: 0,
	note: null as Note | null,
	sheet: null as "about" | null,
	// Direction of the last view change (+1 right/forward, -1 left/back) and
	// a counter that restarts the entrance animation on every change.
	animDir: 1,
	viewN: 0,
	focus: { resp: 0, call: 0, set: 0 } as Record<Tab, number>,
	scroll: { resp: 0, call: 0, set: 0 } as Record<Tab, number>,
};

/** The latest snapshot from the core. */
let snap: Snapshot = core.state();

// ---------------------------------------------------------------------------
// Clock: the core is advanced once per second (ETAs, fleeing suspects)
// ---------------------------------------------------------------------------

let secondAcc = 0;

shrike.onTick((dt: number) => {
	secondAcc += dt;
	while (secondAcc >= 1) {
		secondAcc -= 1;
		tickSecond();
	}
});

// The game's world clock (`shrike.game.clock()`): the status bar shows the
// world's "HH:MM", refreshed once per second. "--:--" until the host answers
// once.
let clock = "--:--";

function clockText(): string {
	const t = shrike.game.clock();
	if (t) {
		clock = `${String(t.hour).padStart(2, "0")}:${String(t.minute).padStart(2, "0")}`;
	}
	return clock;
}

/** The unit a sent call is waiting for. */
function sentUnit(): Unit | null {
	const c = snap.call;
	if (c.state !== "sent" || !c.unit) return null;
	const sc = snap.scenes[0];
	return sc ? sc.units.find((u) => u.id === c.unit) || null : null;
}

/** What the bus topic `shrike.911.call` depends on. */
function callKey(): string {
	const c = snap.call;
	const u = sentUnit();
	return [c.state, c.service || "", c.unit || "", u ? u.status : "", u ? u.eta : ""].join("|");
}

let lastCallKey = "";

function tickSecond(): void {
	clockText();
	// The game's language can change (rare: it usually needs a restart); the
	// dictionary follows it. Notes are dropped: they are in the old language.
	if (refreshLang()) {
		state.note = null;
		shrike.log("shrike 911: language " + lang());
		publishCall();
	}
	snap = core.advance(1);
	if (callKey() !== lastCallKey) publishCall();
}

// ---------------------------------------------------------------------------
// Actions (each goes through the core and confirms with a toast)
// ---------------------------------------------------------------------------

function setNote(text: string, ok: boolean): void {
	state.note = { text, ok, tab: state.tab };
}

function publishCall(): void {
	const c = snap.call;
	const sc = snap.scenes[0];
	lastCallKey = callKey();
	const u = sentUnit();
	if (c.state === "sent" && u) {
		shrike.bus.publish("shrike.911.call", {
			state: "sent",
			service: c.service || "",
			unit: u.name,
			eta: u.eta,
			scene: sceneName(sc),
			sceneId: sc.id,
		});
	} else {
		shrike.bus.publish("shrike.911.call", { state: c.state, scene: sceneName(sc), sceneId: sc.id });
	}
}

function switchScene(dir: number): void {
	const n = snap.scenes.length;
	if (n < 2) return;
	state.scene = (state.scene + dir + n) % n;
	state.animDir = dir;
	state.viewN++;
	shrike.log("shrike 911: scene " + snap.scenes[state.scene].id);
}

function dispatch(target: "self" | "wp"): void {
	const sc = target === "wp" ? snap.scenes.find((s) => s.waypoint) : snap.scenes[0];
	if (!sc) return;
	snap = core.dispatch(target);
	const after = target === "wp" ? snap.scenes.find((s) => s.waypoint) : snap.scenes[0];
	const name = after && after.units.length ? after.units[after.units.length - 1].name : "";
	const msg = dict().dispatched(name);
	setNote(msg, true);
	shrike.log("shrike 911: dispatch " + name + " -> " + sc.id);
	shrike.toast(msg, "success");
}

function dial(): void {
	snap = core.dial();
	state.animDir = 1;
	state.viewN++;
	state.focus.call = 0;
	shrike.log("shrike 911: dial 911");
	shrike.toast(dict().calling, "info");
}

function chooseService(key: string): void {
	const v = service(key);
	if (!v) return;
	snap = core.choose(key);
	state.animDir = 1;
	state.viewN++;
	state.focus.call = 0;
	shrike.log("shrike 911: call sent to " + key + " (" + v.unit + ")");
	shrike.toast(dict().serviceDispatched(v.label, v.unit, v.eta), "success");
	publishCall();
}

function endCall(): void {
	if (snap.call.state === "idle") return;
	snap = core.hangup();
	state.focus.call = 0;
	state.animDir = -1;
	state.viewN++;
	shrike.toast(dict().callEnded, "info");
	shrike.log("shrike 911: call ended");
	publishCall();
}

function saveSettings(): void {
	shrike.storage.plain.set(STORE_KEY, snap.settings);
}

function toggle(key: string): void {
	const row = allRows().find((r) => r.key === key);
	if (!row) return;
	const on = !snap.settings[key];
	snap = core.set(key, on);
	saveSettings();
	const d = dict();
	setNote(d.updated(row.label, on), true);
	shrike.log("shrike 911: setting " + key + " = " + on);
	shrike.toast(d.toggled(row.label, on), "info");
}

function resetSettings(): void {
	snap = core.reset();
	saveSettings();
	const msg = dict().reset;
	setNote(msg, true);
	shrike.log("shrike 911: settings reset to defaults");
	shrike.toast(msg, "success");
}

// ---------------------------------------------------------------------------
// Focus
// ---------------------------------------------------------------------------

function focusIds(tab: Tab): string[] {
	if (tab === "resp") {
		const ids = ["scene", "dispatch:self"];
		if (snap.scenes.some((s) => s.waypoint)) ids.push("dispatch:wp");
		return ids;
	}
	if (tab === "call") {
		if (snap.call.state === "idle") return ["dial"];
		if (snap.call.state === "menu") return services().map((s) => "svc:" + s.key).concat(["hangup"]);
		return ["endcall"];
	}
	const ids: string[] = [];
	for (const g of SETTINGS) for (const r of g.rows) ids.push("set:" + r.key);
	ids.push("about", "reset");
	return ids;
}

function focusedId(tab: Tab): string {
	const ids = focusIds(tab);
	let f = state.focus[tab];
	if (f < 0) f = 0;
	if (f >= ids.length) f = ids.length - 1;
	state.focus[tab] = f;
	return ids[f] || "";
}

function moveFocus(delta: number): void {
	const ids = focusIds(state.tab);
	if (!ids.length) return;
	const n = ids.length;
	state.focus[state.tab] = (((state.focus[state.tab] + delta) % n) + n) % n;
}

function switchTab(dir: number): void {
	const list = tabs();
	const i = list.findIndex((t) => t.id === state.tab);
	state.tab = list[(i + dir + list.length) % list.length].id;
	state.animDir = dir;
	state.viewN++;
	state.note = null;
	shrike.log("shrike 911: tab " + state.tab);
}

function activate(): void {
	const fid = focusedId(state.tab);
	if (state.tab === "resp") {
		if (fid === "scene") switchScene(1);
		else if (fid === "dispatch:self") dispatch("self");
		else if (fid === "dispatch:wp") dispatch("wp");
	} else if (state.tab === "call") {
		if (fid === "dial") dial();
		else if (fid.startsWith("svc:")) chooseService(fid.slice(4));
		else if (fid === "hangup" || fid === "endcall") endCall();
	} else if (state.tab === "set") {
		if (fid === "about") {
			state.sheet = "about";
			shrike.log("shrike 911: about sheet");
		} else if (fid === "reset") resetSettings();
		else if (fid.startsWith("set:")) toggle(fid.slice(4));
	}
}

function onKey(key: string): void {
	if (state.sheet === "about") {
		if (key === "accept" || key === "back") state.sheet = null;
		return;
	}
	if (key === "up") moveFocus(-1);
	else if (key === "down") moveFocus(1);
	else if (key === "left" || key === "right") {
		const dir = key === "left" ? -1 : 1;
		if (state.tab === "resp" && focusedId("resp") === "scene") switchScene(dir);
		else switchTab(dir);
	} else if (key === "accept") activate();
	else if (key === "back") {
		if (snap.call.state !== "idle") endCall();
		else shrike.phone.close();
	}
}

// ---------------------------------------------------------------------------
// Components (Kestrel UI Engine UI kit: HTML-like TSX subset)
// ---------------------------------------------------------------------------

function Chip(props: { text: string; color?: string; bg?: string; border?: string }) {
	return (
		<div
			style={{
				paddingX: px(8),
				paddingY: px(3),
				borderRadius: 999,
				backgroundColor: props.bg || SURF2,
				borderWidth: props.border ? 1 : 0,
				borderColor: props.border || CLEAR,
			}}
		>
			<div style={{ fontSize: px(11), fontWeight: 600, color: props.color || "#c6d2e4" }}>{props.text}</div>
		</div>
	);
}

function StatusBar() {
	return (
		<div
			style={{
				height: STATUS_H,
				paddingX: 40,
				display: "flex",
				flexDirection: "row",
				justifyContent: "space-between",
				alignItems: "center",
			}}
		>
			<div style={{ fontSize: 22, fontWeight: 600, color: "rgba(255,255,255,0.86)" }}>{clockText()}</div>
			<div style={{ display: "flex", flexDirection: "row", alignItems: "center", gap: 10 }}>
				<div style={{ fontSize: 20, fontWeight: 600, color: "rgba(255,255,255,0.78)" }}>5G</div>
				<div
					style={{
						width: 36,
						height: 18,
						borderWidth: 2,
						borderColor: "rgba(255,255,255,0.55)",
						borderRadius: 5,
						padding: 2,
						display: "flex",
						flexDirection: "row",
						alignItems: "center",
					}}
				>
					<div style={{ width: 24, height: 10, backgroundColor: "rgba(255,255,255,0.9)", borderRadius: 2 }} />
				</div>
			</div>
		</div>
	);
}

function TabBar(props: { tab: Tab; w: number }) {
	// Kestrel UI Engine's TabBar: the pill slides between the tabs and the
	// labels light up as it passes under them.
	return KitTabBar({ tabs: tabs(), active: props.tab, width: props.w, height: TABS_H, pillWidth: 116, key: "911" });
}

function PageHeader(props: { kicker: string; title: string; badge?: any }) {
	return (
		<div
			style={{
				height: 100,
				paddingX: PAD,
				// The text sits at the top of the header's box, leaving a gap
				// above the first card (the badge rides along with the title).
				paddingBottom: 24,
				display: "flex",
				flexDirection: "row",
				justifyContent: "space-between",
				alignItems: "flex-end",
			}}
		>
			<div style={{ display: "flex", flexDirection: "column" }}>
				<div style={{ fontSize: 17, fontWeight: 700, color: MUTED }}>{props.kicker}</div>
				<div style={{ fontSize: 36, fontWeight: 700, color: TEXT, marginTop: 2 }}>{props.title}</div>
			</div>
			{props.badge ? props.badge : null}
		</div>
	);
}

const UNIT_H = 88;

function UnitRow(props: { u: Unit }) {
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

function ListCard(props: { units: Unit[] }) {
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

function listCardH(n: number): number {
	return n ? n * (UNIT_H + 1) + 6 : 160;
}

function aboutRows(): [string, string][] {
	const d = dict();
	return [
		[d.aboutAuthor, "chencu5958"],
		[d.aboutLicense, "MPL-2.0"],
		[d.aboutSource, "github.com/chencu5958/Shrike"],
	];
}

// The animated styles of the current tree. The kit draws a cached tree as is,
// so entrance / sheet animations mutate these objects in place each frame.
const anim: { page: any; sheetDim: any; sheetCard: any } = { page: null, sheetDim: null, sheetCard: null };

function AboutSheet(props: { w: number; height: number; focused: boolean }) {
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

// ---------------------------------------------------------------------------
// Pages: each page is a list of fixed-height blocks; the content area is a
// clip box with the blocks translated by `scroll` so the focused row stays
// visible.
// ---------------------------------------------------------------------------

interface Block {
	h: number;
	focus?: string | string[];
	/** Focus ids inside a block whose rows scroll on their own. */
	rows?: { id: string; top: number; h: number }[];
	node: any;
}

interface Page {
	blocks: Block[];
	total: number;
	scroll: number;
}

function ActionButton(props: { text: string; focused: boolean; glow?: number }) {
	// `glow` (0..1) fades the highlight in; the layout (border width) follows
	// `focused` so nothing shifts while it fades.
	const g = props.focused ? (props.glow ?? 1) : 0;
	return (
		<div
			style={{
				height: 84,
				borderRadius: 22,
				backgroundColor: "rgba(255,84,104," + (0.04 + 0.08 * g).toFixed(3) + ")",
				borderWidth: props.focused ? 2 : 1,
				borderColor: props.focused
					? "rgba(255,84,104," + (0.28 + 0.72 * g).toFixed(3) + ")"
					: "rgba(255,84,104,0.28)",
				display: "flex",
				flexDirection: "row",
				alignItems: "center",
				justifyContent: "center",
			}}
		>
			<div style={{ fontSize: 24, fontWeight: 700, color: "#ff9aa6" }}>{props.text}</div>
		</div>
	);
}

function responseBlocks(w: number): Block[] {
	const sc = snap.scenes[state.scene];
	const d = dict();
	const fid = focusedId("resp");
	const glow = focusGlow(fid);
	const total = snap.scenes.reduce((n, s) => n + s.units.length, 0);
	const evading = sc.evading > 0;
	const enr = sc.units.filter((u) => u.status === "enroute").length;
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
							{d.sceneBadge(snap.scenes.length, total)}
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
	blocks.push({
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
	});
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
				<div style={{ fontSize: 20, color: DIM }}>{sc.units.length ? d.sortedByDistance : ""}</div>
			</div>
		),
	});
	blocks.push({ h: listCardH(sc.units.length) + 8, node: <ListCard units={sc.units} /> });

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

function callBlocks(w: number): Block[] {
	const c = snap.call;
	const d = dict();
	const fid = focusedId("call");
	const glow = focusGlow(fid);
	const blocks: Block[] = [];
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
	const u = sentUnit() as Unit;
	const arrived = u.status === "onscene";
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
					{arrived ? d.arrived : d.eta(u.name, u.eta)}
				</div>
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

const SET_ROW_H = 104;

// Animations are ticked by the draw callback, which has no dt: the tweens
// read the host clock themselves (`shrike.now()`).

/** Focus highlight fade-in (0..1) of the focus id `id` (the draw callback ticks it). */
function focusGlow(id: string): number {
	if (lastGlow && lastGlow !== id) shrike.anim.forget("911.glow:" + lastGlow);
	lastGlow = id;
	const t = shrike.anim.to("911.glow:" + id, 1, { from: 0, duration: 150, ease: "outCubic" });
	t.tick();
	return t.value;
}
let lastGlow = "";

/** What is on screen: tab, scene (response) or call state (call). */
function viewKey(): string {
	if (state.tab === "call") return "call:" + snap.call.state;
	if (state.tab === "resp") return "resp:" + snap.scenes[state.scene].id;
	return state.tab;
}

/** 0..1 entrance of the current view: restarts on every tab / scene / call change. */
function viewEnter(): number {
	const key = "911.view:" + state.viewN + ":" + viewKey();
	if (lastView && lastView !== key) shrike.anim.forget(lastView);
	lastView = key;
	const t = shrike.anim.to(key, 1, { from: 0, duration: 240, ease: "outCubic" });
	t.tick();
	return t.value;
}
let lastView = "";

/** The part of the snapshot the current tab draws (part of the tree cache key). */
function snapKey(): string {
	if (state.tab === "set") return JSON.stringify(snap.settings);
	if (state.tab === "call") return JSON.stringify(snap.call);
	return JSON.stringify(snap.scenes);
}

function setBlocks(w: number): Block[] {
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

function buildPage(tab: Tab, w: number, viewH: number): Page {
	const blocks = tab === "resp" ? responseBlocks(w) : tab === "call" ? callBlocks(w) : setBlocks(w);
	const fid = focusedId(tab);
	let y = 8;
	let focusTop = 0;
	let focusH = 0;
	// The first focusable block: the page header sits above it, so scrolling
	// back up to it has to stop with the header in view.
	let firstTop = -1;
	for (const b of blocks) {
		if (firstTop < 0 && (b.focus || (b.rows && b.rows.length))) firstTop = y;
		const hit = b.focus === fid || (Array.isArray(b.focus) && b.focus.indexOf(fid) >= 0);
		if (hit) {
			focusTop = y;
			focusH = b.h;
		} else if (b.rows) {
			// A row of a card: only the row has to be on screen, not the card.
			const row = b.rows.find((r) => r.id === fid);
			if (row) {
				focusTop = y + row.top;
				focusH = row.h;
			}
		}
		y += b.h;
	}
	let scroll = state.scroll[tab];
	const keep = firstTop < 0 ? 0 : firstTop - 8;
	if (focusTop - keep < scroll) scroll = Math.max(0, focusTop - keep);
	if (focusTop + focusH > scroll + viewH) scroll = focusTop + focusH - viewH;
	const max = Math.max(0, y - viewH);
	if (scroll > max) scroll = max;
	if (scroll < 0) scroll = 0;
	state.scroll[tab] = scroll;
	return { blocks, total: y, scroll };
}

function hintText(): string {
	const d = dict();
	if (state.sheet === "about") return d.hintClose;
	if (state.tab === "resp" && focusedId("resp") === "scene") return d.hintScene;
	return d.hintPage;
}

function App(props: { w: number; height: number; page: Page }) {
	const contentH = props.height - STATUS_H - HINT_H - TABS_H;
	return (
		<div
			style={{
				width: "100%",
				height: props.height,
				backgroundColor: BG,
				display: "flex",
				flexDirection: "column",
			}}
		>
			<div
				style={{
					position: "absolute",
					left: 0,
					top: 0,
					width: "100%",
					height: 420,
					background: "linear-gradient(180deg, rgba(18,32,58,0.95), rgba(5,8,14,0))",
				}}
			/>
			<StatusBar />
			<ScrollBox height={contentH} scrollY={props.page.scroll}>
				<div
					style={
						(anim.page = {
							// The page is one absolutely positioned block: its width
							// resolves to the whole display (an in-flow child would
							// wrap the unit chips and badges). New views slide in
							// from the side they came from and fade in: the draw
							// callback sets `translateX` / `opacity` each frame.
							position: "absolute",
							left: 0,
							top: 0,
							translateX: 0,
							width: "100%",
							height: props.page.total,
							opacity: 1,
						})
					}
				>
					{props.page.blocks.map((b) => (
						<div style={{ height: b.h }}>{b.node}</div>
					))}
				</div>
			</ScrollBox>
			<div
				style={{
					height: HINT_H,
					display: "flex",
					flexDirection: "row",
					alignItems: "center",
					justifyContent: "center",
				}}
			>
				<div style={{ fontSize: 18, color: DIM }}>{hintText()}</div>
			</div>
			<TabBar tab={state.tab} w={props.w} />
			{state.sheet === "about" ? <AboutSheet w={props.w} height={props.height} focused={true} /> : null}
		</div>
	);
}

// Publish the initial (idle) call state so VISE can read `shrike.911.call`
// from the start.
publishCall();

// The callback's size parameter is `height`, not `h`: esbuild treats a local
// `h` as the JSX factory and breaks the render call.
// The tree is rebuilt only when `treeKey` changes; `render` then re-emits the
// cached tree (see `render`'s `key` in the kit). Animations that only move or
// fade things mutate `anim.*` in place.
let treeKey = "";
let tree: any = null;

shrike.phone.app(
	ID,
	LABEL,
	(w: number, height: number, taps: number, opened?: boolean) => {
		// Core learns the game's language on its first tick; pick a change up
		// here too so the very first frame is already in the right language.
		if (refreshLang()) {
			state.note = null;
			shrike.log("shrike 911: language " + lang());
		}
		const keys = shrike.phone.keys();
		if (opened) {
			shrike.log("shrike 911: open on the " + w + "x" + height + " display, tab " + state.tab);
			treeKey = "";
		} else {
			if (taps > 0) switchTab(1);
			for (const key of keys) onKey(key);
		}
		const contentH = height - STATUS_H - HINT_H - TABS_H;
		const enter = viewEnter();
		const glow = focusGlow(focusedId(state.tab));
		let sheet = 0;
		if (state.sheet === "about") {
			const t = shrike.anim.to("911.sheet", 1, { from: 0, duration: 240, ease: "outCubic" });
			t.tick();
			sheet = t.value;
		} else {
			shrike.anim.forget("911.sheet");
		}
		// Everything that changes the tree itself (not just a draw-time style).
		shrike.spanBegin("911.key");
		const key = [
			w,
			height,
			state.tab,
			state.scene,
			state.focus[state.tab],
			state.sheet || "",
			snapKey(),
			lang(),
			clockText(),
			glow.toFixed(2),
			state.note ? state.note.text + (state.note.ok ? "1" : "0") : "",
		].join("|");
		shrike.spanEnd();
		if (key !== treeKey || !tree) {
			anim.page = anim.sheetDim = anim.sheetCard = null;
			shrike.spanBegin("911.page");
			tree = <App w={w} height={height} page={buildPage(state.tab, w, contentH - 12)} />;
			shrike.spanEnd();
			treeKey = key;
		}
		if (anim.page) {
			anim.page.translateX = Math.round((1 - enter) * state.animDir * 56);
			anim.page.opacity = 0.35 + 0.65 * enter;
		}
		if (state.sheet === "about") {
			if (anim.sheetDim) anim.sheetDim.opacity = sheet;
			if (anim.sheetCard) {
				anim.sheetCard.opacity = sheet;
				anim.sheetCard.translateY = Math.round((1 - sheet) * 260);
			}
		}
		render(tree, 0, 0, w, height, key);
	},
	{ keys: { back: "backspace" }, icon: "icon.png" },
);
