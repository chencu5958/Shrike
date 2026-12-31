/// <reference path="../../../sdk/shrike.d.ts" />
// Shrike phone app - TSX + the Kestrel UI Engine UI kit, bundled to extensions/dist/phone/phone.js.
//
// Core's own app: the host puts the "Shrike Core (TS)" tile on the phone home
// grid, and this extension draws its screen on the phone display while the
// tile's screen is up.
// The screen is a component tree laid out by @shrike/ui (HTML-like JSX,
// CSS-like style objects) and drawn through shrike.ui.*; inside an app's draw
// callback those calls go to the phone display (690 x 1206) and the host shows
// it on the 3D phone in the player's hand.
import { h, Fragment, render } from "@shrike/ui";

shrike.log("phone app extension loaded (TypeScript)");

function Pill(props: { text: string; color: string }) {
	return (
		<div style={{ paddingX: 16, paddingY: 6, borderRadius: 999, backgroundColor: props.color }}>
			<div style={{ fontSize: 26, fontWeight: 600, color: "#0a0d12" }}>{props.text}</div>
		</div>
	);
}

function App(props: { w: number; h: number }) {
	return (
		<div style={{ width: "100%", height: props.h, backgroundColor: "#0a0d12", padding: 48 }}>
			<div style={{ display: "flex", flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
				<div style={{ fontSize: 52, fontWeight: 700, color: "#ffffff" }}>Shrike Core (TS)</div>
				<Pill text="0.1.0" color="#ffb840" />
			</div>
			<div style={{ height: 3, backgroundColor: "#404c66", marginTop: 32, marginBottom: 44 }} />
			<div style={{ fontSize: 40, fontWeight: 600, color: "#d9e6ff" }}>Hello World</div>
			<div style={{ fontSize: 30, color: "#99a6bf", marginTop: 20 }}>Test app · Core 0.1.0</div>
			<div style={{ fontSize: 26, color: "#808ca6", marginTop: 40 }}>
				A TSX screen laid out by the Kestrel UI Engine UI kit, drawn on the phone display.
			</div>
		</div>
	);
}

// The tile (Core's own "Shrike Core (TS)") opens the app: Core calls the
// callback only while this app's screen is up, and `opened` is the tick a tile
// launch put it up. Putting the phone away closes the screen.
//
// The callback's size parameter is `height`, not `h`: esbuild treats a local
// `h` as the JSX factory and breaks the render call.
shrike.phone.app("shrike_core", "Shrike Core (TS)", (w: number, height: number, _taps: number, opened?: boolean) => {
	if (opened) shrike.toast("Test toast from the phone app", "info");
	// A static screen: the kit caches the tree and re-sends the same ops.
	render(<App w={w} h={height} />, 0, 0, w, height, w + "x" + height);
});
