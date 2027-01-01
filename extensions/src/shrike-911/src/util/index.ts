// Small helpers shared by the app.

/** Two-digit clock number ("09"). */
export function pad2(n: number): string {
	return String(n).padStart(2, "0");
}
