// The mock dispatch core: the same model as the SRK module, in TypeScript
// (browser preview, dev, or a package that ships no module).

import type { Call, CoreApi, Role, Scene, Snapshot, Unit } from "./types";
import { defaults, service } from "./data";

/** The mock: the same model as the module, in TypeScript. */
export function mockCore(initial: Record<string, boolean>): CoreApi {
	let settings = initial;
	const scenes: Scene[] = [
		{
			id: "self",
			waypoint: false,
			tier: 0,
			shooters: 0,
			evading: 0,
			quiet: 0,
			water: false,
			fire: 0,
			injured: 0,
			blocked: 0,
			assault: false,
			units: [],
		},
		{
			id: "wp",
			waypoint: true,
			tier: 0,
			shooters: 0,
			evading: 0,
			quiet: 0,
			water: false,
			fire: 0,
			injured: 0,
			blocked: 0,
			assault: false,
			units: [],
		},
	];
	const call: Call = { state: "idle" };
	let nextId = 1;
	let patrolN = 1;
	let swatN = 1;
	let airN = 1;
	let fireN = 1;
	let emsN = 1;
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
		// The call ends with the unit it sent (scene resolved or unit gone).
		if (call.state === "sent" && call.unit && !scenes.some((sc) => sc.units.some((u) => u.id === call.unit))) {
			call.state = "idle";
			call.service = undefined;
			call.unit = undefined;
		}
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

