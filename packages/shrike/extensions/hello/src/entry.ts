/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike hello extension - TypeScript, bundled to extensions/hello/hello.js.
//
// It runs inside Shrike Core's embedded QuickJS runtime. The only API it
// has is the `shrike` global: log, emit (to the VISE event bus), command
// and onTick. No natives, no entity handles.

const TEXT = "Hello World";

shrike.log("hello extension loaded (TypeScript)");
shrike.emit("shrike.hello", { text: TEXT, from: "shrike-ext" });

shrike.onTick((dt: number) => {
	if (dt >= 1.0) shrike.command({ kind: "stand_down" });
});
