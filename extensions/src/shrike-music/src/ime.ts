// A small pinyin IME for the app's own text field: VISE hands the plugin key
// codes only (no Windows IME text), so the typing experience is built here:
// letters compose pinyin, the candidate bar lists the words / characters,
// digits or Space pick one, arrows page through the list.
//
// Tables come from `pinyin-data.ts` (GB2312 hanzi of the package's SC font
// subset only). The syllable table is parsed on first use; the word list
// (55 000 pinyin keys) stays one string and is looked up with `indexOf`:
// building a Map of it takes longer than the 50 ms extension tick budget and
// QuickJS interrupts the whole draw callback (blank screen).
import { PHRASES, SYLLABLES } from "./pinyin-data";

/** One candidate: `text` is appended and `consume` letters of the
 * composition are used up (the rest stays composing). */
export interface Candidate {
	text: string;
	consume: number;
}

interface Tables {
	syll: Map<string, string>;
	keys: string[];
	/** `"\n" + ` word lines `key:w1,w2,...\n` */
	phr: string;
}

let tables: Tables | null = null;

function load(): Tables {
	if (tables) return tables;
	const syll = new Map<string, string>();
	for (const line of SYLLABLES.split("\n")) {
		const c = line.indexOf(":");
		if (c > 0) syll.set(line.slice(0, c), line.slice(c + 1));
	}
	tables = { syll, keys: Array.from(syll.keys()).sort(), phr: "\n" + PHRASES };
	return tables;
}

/** Parse the syllable table ahead of the first keystroke (cheap). */
export function imePrepare(): void {
	load();
}

/** How many candidates a page shows (the digits 1-9 pick them). */
export const IME_PAGE = 9;

/** Longest prefix of `s` that is a complete pinyin syllable ("" if none). */
function longestSyllable(t: Tables, s: string): string {
	for (let n = Math.min(6, s.length); n >= 1; n--) {
		if (t.syll.has(s.slice(0, n))) return s.slice(0, n);
	}
	return "";
}

/** The words whose pinyin is exactly `comp` (the line `\n<comp>:w1,w2,...`). */
function phraseFor(t: Tables, comp: string): string[] | null {
	const key = "\n" + comp + ":";
	const i = t.phr.indexOf(key);
	if (i < 0) return null;
	const from = i + key.length;
	let to = t.phr.indexOf("\n", from);
	if (to < 0) to = t.phr.length;
	return t.phr.slice(from, to).split(",");
}

/**
 * Candidates for the composition `comp` (lower-case letters):
 *   1. the whole composition as a word from the phrase table (周杰伦, 晴天...)
 *   2. the characters of its first complete syllable (liang -> 两 量 良...)
 *   3. for a syllable still being typed (n -> 那 你 南...), the best
 *      character of every syllable that starts with it
 *   4. the raw letters, so an English word can always be committed
 */
export function imeCandidates(comp: string): Candidate[] {
	if (!comp) return [];
	const t = load();
	const out: Candidate[] = [];
	const push = (text: string, consume: number) => {
		for (const c of out) if (c.text === text && c.consume === consume) return;
		out.push({ text, consume });
	};
	const words = phraseFor(t, comp);
	if (words) for (const w of words) push(w, comp.length);
	const s = longestSyllable(t, comp);
	if (s) {
		for (const ch of t.syll.get(s) || "") push(ch, s.length);
	} else {
		for (const k of t.keys) {
			if (k.startsWith(comp)) push((t.syll.get(k) || "").charAt(0), comp.length);
		}
	}
	push(comp, comp.length);
	return out;
}
