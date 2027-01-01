// The stylesheet of the 911 app: `app.css` is registered with the kit's CSS
// engine (`registerCss`, sdk/css.ts) when the extension loads, and the views
// put class names on their elements:
//
//   <div class="chip chip--danger">
//
// `strict: true`: the sheet is written in standard CSS3 only; a property,
// selector or transform the engine cannot honour throws at load, so a typo or
// a kit-only name like `padding-x` fails on the first frame instead of
// silently doing nothing.
import { registerCss } from "@shrike/ui";
import sheet from "./app.css";

registerCss(sheet, { strict: true });
