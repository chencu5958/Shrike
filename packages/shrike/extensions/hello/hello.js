"use strict";
(() => {
  // ../../packages/shrike/extensions/hello/src/entry.ts
  var TEXT = "Hello World";
  shrike.log("hello extension loaded (TypeScript)");
  shrike.emit("shrike.hello", { text: TEXT, from: "shrike-ext" });
  shrike.onTick((dt) => {
    if (dt >= 1) shrike.command({ kind: "stand_down" });
  });
})();
