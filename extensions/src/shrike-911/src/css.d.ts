// `import sheet from "./app.css"` gives the stylesheet text (esbuild loads
// `.css` as text, see `scripts/build.mjs`).
declare module "*.css" {
	const text: string;
	export default text;
}
