// Test helper for the node tests of the UI kit: replay a `shrike.ui.batch`
// op list (the flat number list the kit sends; codes in `sdk/shrike.d.ts`)
// through a recording `shrike.ui`.
export function decodeBatch(nums, texts, ui) {
	const t = texts || [];
	let i = 0;
	let k = 0;
	while (i < nums.length) {
		const c = nums[i++];
		if (c === 0) {
			ui.rect(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
			i += 9;
		} else if (c === 1) {
			ui.rectOutline(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9]);
			i += 10;
		} else if (c === 2) {
			ui.line(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
			i += 9;
		} else if (c === 3) {
			ui.gradient(nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9], nums[i + 10], nums[i + 11], nums[i + 12], nums[i + 13]);
			i += 14;
		} else if (c === 4) {
			ui.clip(nums[i], nums[i + 1], nums[i + 2], nums[i + 3]);
			i += 4;
		} else if (c === 5) {
			ui.unclip();
		} else if (c === 6) {
			ui.text(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8]);
			i += 9;
		} else if (c === 7) {
			ui.textMax(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9]);
			i += 10;
		} else if (c === 8) {
			// 8: picture (x y w h alpha maxSide + next two texts: id, file).
			const id = t[k++];
			const file = t[k++];
			if (ui.picture) ui.picture(id || "", file || "", nums[i], nums[i + 1], nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5]);
			i += 6;
		} else if (c === 9) {
			// 9: text with letter spacing (maxWidth, letterSpacing + next text).
			ui.textMax(nums[i], nums[i + 1], t[k++] || "", nums[i + 2], nums[i + 3], nums[i + 4], nums[i + 5], nums[i + 6], nums[i + 7], nums[i + 8], nums[i + 9], nums[i + 10]);
			i += 11;
		} else {
			return;
		}
	}
}
