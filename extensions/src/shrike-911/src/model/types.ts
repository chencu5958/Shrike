// Shapes shared by the core, the app state and the views.

export type Tab = "resp" | "call" | "set";
export type Role = "patrol" | "swat" | "air" | "ems" | "fire" | "k9" | "tow" | "boat" | "tank";
export type UnitStatus = "enroute" | "onscene" | "searching" | "idle" | "treating" | "fighting" | "towing";
export type CallState = "idle" | "menu" | "sent";

export interface Unit {
	id: string;
	role: Role;
	name: string;
	status: UnitStatus;
	eta: number;
	total: number;
	dist: number;
}

export interface Scene {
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

export interface Note {
	text: string;
	ok: boolean;
	tab: Tab;
}

export interface Service {
	key: string;
	label: string;
	color: string;
	glyph: string;
	desc: string;
	unit: string;
	eta: number;
	role: Role;
}

export interface SettingRow {
	key: string;
	label: string;
	desc: string;
	def: boolean;
}

export interface SettingGroup {
	title: string;
	beta?: boolean;
	rows: SettingRow[];
}

export type Call = { state: CallState; service?: string; unit?: string };

/** One state snapshot: what the dispatch core answers. */
export interface Snapshot {
	wanted: number;
	call: Call;
	scenes: Scene[];
	settings: Record<string, boolean>;
}

export interface CoreApi {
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

