(() => {
  // ../../packages/shrike/extensions/hello.ts
  var TEXT = "Hello World";
  shrike.log("hello extension loaded (TypeScript)");
  shrike.emit("shrike.hello", { text: TEXT, from: "shrike-ext" });
  shrike.onTick((dt) => {
    if (dt >= 1) shrike.command({ kind: "stand_down" });
  });
})();
