// Which dispatch core the app talks to: the SRK module
// `shrike.srk["shrike-911"]` when the package ships it, otherwise the mock.

import type { CoreApi, Snapshot } from "./types";
import { loadSettings } from "./data";
import { mockCore } from "./mock";

/** The SRK module: each call is the module's function, the reply the new state. */
export function moduleCore(mod: { [fn: string]: (...args: any[]) => any }, saved: Record<string, boolean>): CoreApi {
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
export const core: CoreApi =
	srkModule && typeof srkModule.state === "function" ? moduleCore(srkModule, loadSettings()) : mockCore(loadSettings());
shrike.log("shrike 911: dispatch core = " + (srkModule ? "SRK module shrike-911" : "mock (no SRK module)"));
