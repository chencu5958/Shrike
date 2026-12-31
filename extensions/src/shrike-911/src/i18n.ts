// Shrike 911 — the app's own strings: the entry point (`i18n.ts`).
//
// The language is detected from the game the host is running:
// `shrike.game.language()` returns a tag such as "zh-CN", "zh-TW", "es-ES" or
// "en" ("en" when the host cannot tell). Every Chinese tag uses the Chinese
// strings, every Spanish tag the Spanish ones; everything else uses English.
// `refreshLang()` re-reads the tag, so a language switch (rare: it usually
// needs a restart) is picked up without reloading the app.
//
// The dictionaries live in `lang/`: one file per language (`zh.ts`, `en.ts`,
// `es.ts`) plus `types.ts` with the key list every one of them implements.

import { EN } from "./lang/en";
import { ES } from "./lang/es";
import { ZH } from "./lang/zh";
import type { Dict } from "./lang/types";

export type Lang = "zh" | "en" | "es";
export type { Dict } from "./lang/types";

const DICTS: Record<Lang, Dict> = { zh: ZH, en: EN, es: ES };

/** The language for a game tag: "zh*" -> Chinese, "es*" -> Spanish, else English. */
export function langOf(tag: string): Lang {
	const t = String(tag || "en").toLowerCase();
	if (t.indexOf("zh") === 0) return "zh";
	if (t.indexOf("es") === 0) return "es";
	return "en";
}

/** The language the game is running in. */
export function detectLang(): Lang {
	let tag = "en";
	try {
		tag = String(shrike.game.language() || "en").toLowerCase();
	} catch (e) {
		tag = "en";
	}
	return langOf(tag);
}

let current: Lang = detectLang();

export function lang(): Lang {
	return current;
}

/** The strings of the language the game is running in. */
export function dict(): Dict {
	return DICTS[current];
}

/** Re-read the game's language; true when it changed. */
export function refreshLang(): boolean {
	const next = detectLang();
	if (next === current) return false;
	current = next;
	return true;
}
