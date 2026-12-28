"use strict";
(() => {
  // ../../packages/shrike/extensions/probe/src/entry.ts
  var VERSION = "0.1.0";
  var ITERATIONS = 2e4;
  var frames = 0;
  function work() {
    let x = 0;
    for (let i = 0; i < ITERATIONS; i++) x = (x + i * 31) % 9973;
    return x;
  }
  shrike.log(`debug probe loaded (${VERSION})`);
  shrike.debug.metric("probe", "frames", 0, "f");
  shrike.debug.note("probe", `loaded v${VERSION}`);
  shrike.onTick(
    shrike.profile("probe.work", (dt) => {
      const t0 = shrike.now();
      work();
      const workUs = shrike.now() - t0;
      frames += 1;
      if (frames % 30 === 1) {
        shrike.debug.metric("probe", "frames", frames, "f");
        shrike.debug.metric("probe", "work", workUs, "us");
        shrike.debug.metric("probe", "dt", dt * 1e3, "ms");
        shrike.debug.note("probe", `frame ${frames}: work ${workUs.toFixed(0)} us`);
      }
    })
  );
})();
