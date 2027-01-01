// A page is a list of fixed-height blocks; the content area is a clip box
// with the blocks translated by `scroll` so the focused row stays visible.

export interface Block {
	h: number;
	focus?: string | string[];
	/** Focus ids inside a block whose rows scroll on their own. */
	rows?: { id: string; top: number; h: number }[];
	node: any;
}

export interface Page {
	blocks: Block[];
	total: number;
	scroll: number;
}
