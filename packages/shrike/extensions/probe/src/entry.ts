/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike debug probe - TypeScript, bundled to extensions/probe/probe.js.
//
// Skeleton extension for the DebugUI (F3): it does a little busy work every
// tick inside shrike.profile and publishes numbers through shrike.debug, so
// every DebugUI page has something to show:
//   VM     - probe loaded, 1 tick listener, its tick time
//   Perf   - tick samples with the ext time split out
//   Flame  - ext:probe -> probe.work
//   Custom - the PROBE section (frames, work, dt, notes)

const VERSION = "0.1.0";
const ITERATIONS = 20_000;

let frames = 0;

function work(): number {
	let x = 0;
	for (let i = 0; i < ITERATIONS; i++) x = (x + i * 31) % 9973;
	return x;
}

shrike.log(`debug probe loaded (${VERSION})`);
shrike.debug.metric("probe", "frames", 0, "f");
shrike.debug.note("probe", `loaded v${VERSION}`);

shrike.onTick(
	shrike.profile("probe.work", (dt: number) => {
		const t0 = shrike.now();
		work();
		const workUs = shrike.now() - t0;
		frames += 1;
		// Publish every 30 frames instead of every tick.
		if (frames % 30 === 1) {
			shrike.debug.metric("probe", "frames", frames, "f");
			shrike.debug.metric("probe", "work", workUs, "us");
			shrike.debug.metric("probe", "dt", dt * 1000, "ms");
			shrike.debug.note("probe", `frame ${frames}: work ${workUs.toFixed(0)} us`);
		}
	}),
);
