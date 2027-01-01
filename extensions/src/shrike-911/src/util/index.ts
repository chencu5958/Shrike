// Small helpers shared by the app.

// The prototype was drawn for a 390 x 682 phone screen; the display is
// 690 x 1206, so every length is scaled by 690 / 390.
export function px(n: number): number {
	return Math.round(n * 1.769);
}

/** Two-digit clock number ("09"). */
export function pad2(n: number): string {
	return String(n).padStart(2, "0");
}
