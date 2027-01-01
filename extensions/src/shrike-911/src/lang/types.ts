// Shrike 911 — the shape of one language's strings (`lang/<code>.ts`).
//
// Every language file implements this interface; `i18n.ts` picks the one for
// the game's language. Keys are grouped by the screen that draws them.

export interface Dict {
	// Tabs
	tabResp: string;
	tabCall: string;
	tabSet: string;

	// Scene tiers (index = scene.tier, 0 = standing by)
	tier: string[];

	// Scenes
	sceneSelfName: string;
	sceneSelfSub: string;
	sceneWpName: string;
	sceneWpSub: string;

	// 911 services
	svcPolice: string;
	svcPoliceGlyph: string;
	svcPoliceDesc: string;
	svcFire: string;
	svcFireGlyph: string;
	svcFireDesc: string;
	svcEms: string;
	svcEmsGlyph: string;
	svcEmsDesc: string;

	// Settings: groups and rows (keyed by the row's stable key)
	groupDispatch: string;
	groupBehavior: string;
	groupAuto: string;
	groupExperimental: string;
	beta: string;
	betaNote: string;
	rows: Record<string, { label: string; desc: string }>;

	// Actions (toasts and notes)
	dispatched: (name: string) => string;
	calling: string;
	ringingSub: string;
	serviceDispatched: (label: string, unit: string, eta: number) => string;
	callEnded: string;
	updated: (label: string, on: boolean) => string;
	toggled: (label: string, on: boolean) => string;
	reset: string;

	// Unit rows
	idleSub: string;
	idleChip: string;
	enrouteSub: (dist: number) => string;
	onsceneSub: string;
	onsceneChip: string;
	searchingSub: string;
	searchingChip: string;
	treatingSub: string;
	treatingChip: string;
	fightingSub: string;
	fightingChip: string;
	towingSub: string;
	towingChip: string;

	// Unit list
	emptyTitle: string;
	emptySub: string;
	noScene: string;
	noSceneSub: string;

	// About sheet
	aboutAuthor: string;
	aboutLicense: string;
	aboutSource: string;
	aboutTagline: string;
	// The credit line under the About rows: a brand line, the same in every language.
	aboutPowered: string;
	close: string;

	// Response page
	kickerResponse: string;
	titleResponse: string;
	sceneBadge: (scenes: number, units: number) => string;
	currentScene: string;
	fleeing: (seconds: number) => string;
	shooters: (n: number) => string;
	fireChip: (n: number) => string;
	injuredChip: (n: number) => string;
	blockedChip: (n: number) => string;
	waterChip: string;
	enrouteChip: (n: number) => string;
	unitsChip: (n: number) => string;
	unitsTitle: string;
	sortedByDistance: string;
	dispatchTitle: string;
	dispatchSelf: string;
	dispatchWp: string;

	// Call page
	kickerEmergency: string;
	titleCall: string;
	emergencyCall: string;
	tapToDial: string;
	callTip: string;
	kickerConnected: string;
	titleConnected: string;
	chooseService: string;
	hangUp: string;
	kickerSent: string;
	titleSent: string;
	onTheWay: (label: string) => string;
	arrived: string;
	eta: (unit: string, seconds: number) => string;
	endCall: string;

	// Settings page
	kickerSettings: string;
	titleSettings: string;
	appliesNow: string;
	aboutTitle: string;
	aboutSub: string;
	resetAll: string;
	savedHint: string;

	// Key hints
	hintClose: string;
	hintScene: string;
	hintPage: string;
	hintCancel: string;
}
