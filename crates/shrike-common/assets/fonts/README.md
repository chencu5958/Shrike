# HarmonyOS Sans

`HarmonyOS_Sans.ttf` is a subset of HarmonyOS Sans (variable face, weight axis
`wght` 40–900, default 400) holding only the glyphs the rasterizer needs:
ASCII plus `·`, `–`, `—`, `•` and `…`. It is parsed and rasterized at run time
by `ab_glyph` (see `crates/shrike-layout/src/font.rs`); nothing is pre-baked.
The file is named once in `shrike_common::assets::fonts` (`UI_FILE` / `UI`):
replace the file (or point the name at another face) and every crate follows.

Copyright © 2021-2024 Huawei Device Co., Ltd. All Rights Reserved.

HarmonyOS Sans is distributed under the HarmonyOS Sans Fonts License
Agreement, which permits use, copying, embedding, bundling and redistribution
of the unmodified font provided the copyright notice accompanies it. See
Huawei's HarmonyOS Sans download page for the full license text. If the subset
is considered a modification under that agreement, replace this file with the
unmodified font or with an OFL/Apache-2.0 licensed face of the same metrics.
