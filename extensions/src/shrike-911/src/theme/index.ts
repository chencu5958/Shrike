// Metrics (display pixels) and the colours the components still pass to the
// kit at run time (the focus glow, unit and service badges). The static
// styling lives in `app.css`; what is here is used by the page code to
// compute sizes or animated colours.

export const STATUS_H = 52;
export const HINT_H = 34;
export const TABS_H = 96;
/** Height of one row of the settings list. */
export const SET_ROW_H = 104;

/** Palette triples, for the animated rgba() overrides. */
export const WHITE = [255, 255, 255] as const;
export const BLUE = [77, 163, 255] as const;
export const RED = [255, 84, 104] as const;
export const GOLD = [255, 194, 75] as const;

/** The card outline when nothing is focused (matches `.card` in app.css). */
export const LINE = "rgba(255,255,255,0.085)";
/** The card fill (matches `.card` in app.css). */
export const SURF = "rgba(255,255,255,0.055)";
/** The switch track when it is on. */
export const BLUE_D = "#2f8ef0";

/** Text colours that depend on state at run time (also in app.css). */
export const TEXT = "#eaf1fb";
export const MUTED = "#8794ab";
export const DIM = "#5c6880";
export const OK = "#6ee7ae";
export const BAD = "#ff909c";
export const WARN = "#ffd27a";
export const FLEE = "#ffb3bd";

/** `rgba()` of a palette triple at `a` (0..1), three decimals. */
export function rgba(c: readonly [number, number, number], a: number): string {
	return "rgba(" + c[0] + "," + c[1] + "," + c[2] + "," + a.toFixed(3) + ")";
}

/** The app background (#060a11) as 0..1 channels, for the plain backdrop. */
export const BG_RGB = [6 / 255, 10 / 255, 17 / 255] as const;
