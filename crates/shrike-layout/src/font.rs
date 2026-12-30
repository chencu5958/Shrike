//! The rasterizer's font: HarmonyOS Sans (a variable TrueType face shipped in
//! `crates/shrike-core/assets/fonts/`), parsed and rasterized at run time by
//! `ab_glyph` - glyph outlines come straight from the file, nothing is
//! pre-baked.
//!
//! The three styles are instances of the same variable face: `Plain` is the
//! default wght 400, `Bold` is wght 700, `Condensed` is the regular weight
//! scaled to 82% width.
//!
//! Coverage masks are cached per (style, size, character): a glyph is
//! rasterized once and reused on every frame.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, VariableFont};

/// The font file (HarmonyOS Sans, variable; see `assets/fonts/README.md`).
/// It only carries the ASCII face (342 KB): the plugin binary and the wasm
/// preview stay small. The file is named in `shrike_common::assets::fonts`.
pub static FONT_BYTES: &[u8] = shrike_common::assets::fonts::UI;

/// The optional CJK face, loaded at run time by [`load_fallback`]: a
/// HarmonyOS Sans SC subset (GB2312 + punctuation, ~4.4 MB) that the package
/// ships in its asset tier (`textures/media/fonts/`, which VISE does not count
/// against the 32 MiB core payload). Without it, glyphs missing from the
/// embedded face draw nothing (the browser preview stays ASCII only).
static FALLBACK: OnceLock<Option<[FontRef<'static>; 3]>> = OnceLock::new();

/// Load the CJK fallback face from `path` (a TrueType file). Returns true when
/// the file was read and parsed; the faces are installed once per process.
pub fn load_fallback(path: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let Ok(faces) = faces_from(Box::leak(bytes.into_boxed_slice())) else { return false };
    FALLBACK.set(Some(faces)).is_ok()
}

/// Whether a CJK fallback face is installed (for diagnostics / tests).
pub fn has_fallback() -> bool {
    matches!(FALLBACK.get(), Some(Some(_)))
}

/// One variable face as the three styles, or an error when it is not a font.
fn faces_from(bytes: &'static [u8]) -> Result<[FontRef<'static>; 3], ()> {
    let plain = FontRef::try_from_slice(bytes).map_err(|_| ())?;
    let mut bold = plain.clone();
    let _ = bold.set_variation(b"wght", 700.0);
    Ok([plain.clone(), bold, plain])
}

fn fallback_face(style: Style) -> Option<&'static FontRef<'static>> {
    FALLBACK.get()?.as_ref().map(|f| &f[style.code() as usize])
}

/// The face that has `ch`: the embedded ASCII face first, else the fallback.
fn face_for(style: Style, ch: char) -> Option<&'static FontRef<'static>> {
    if let Some(font) = face(style) {
        if font.glyph_id(ch).0 != 0 {
            return Some(font);
        }
    }
    fallback_face(style)
}

/// Which face of the one font to draw with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    /// The font as it is (wght 400).
    Plain,
    /// The wght 700 instance of the variable face.
    Bold,
    /// The regular weight squeezed horizontally: narrow headings.
    Condensed,
}

impl Style {
    /// Map the UI kit's text weight (0 regular, 1 semibold, 2 bold).
    pub fn from_weight(weight: i32) -> Self {
        match weight {
            1 | 2 => Style::Bold,
            _ => Style::Plain,
        }
    }

    fn code(self) -> u8 {
        match self {
            Style::Plain => 0,
            Style::Bold => 1,
            Style::Condensed => 2,
        }
    }

    fn condense(self) -> f32 {
        match self {
            Style::Condensed => 0.82,
            _ => 1.0,
        }
    }
}

/// One rasterized glyph: an 8-bit coverage mask and where it sits.
#[derive(Debug)]
pub struct Glyph {
    pub w: u32,
    pub h: u32,
    /// Pixels from the pen position to the mask's left edge.
    pub xoff: i32,
    /// Pixels from the baseline (downwards, negative is above) to the mask's
    /// top edge.
    pub yoff: i32,
    /// Pixels the pen moves on (at the rasterized size).
    pub advance: f32,
    pub mask: Vec<u8>,
}

/// Cap height as a fraction of the font size: the rasterizer puts the top of
/// capital letters at the text's y.
pub fn cap_ratio() -> f32 {
    static CAP: OnceLock<f32> = OnceLock::new();
    *CAP.get_or_init(|| {
        let Some(font) = face(Style::Plain) else { return 0.7 };
        let id = font.glyph_id('H');
        // A scale that leaves the outline in font units (factor 1.0).
        let scale = PxScale::from(font.height_unscaled());
        let glyph = ab_glyph::Glyph { id, scale, position: ab_glyph::point(0.0, 0.0) };
        let upem = font.units_per_em().unwrap_or(1000.0);
        match font.outline_glyph(glyph) {
            Some(og) if og.px_bounds().min.y < 0.0 => -og.px_bounds().min.y / upem,
            _ => 0.7,
        }
    })
}

/// Vertical metrics of the UI face (HarmonyOS Sans / HarmonyOS Sans SC), as
/// fractions of the font size: ascent and descent of the line box, and where
/// the rasterizer's text `y` sits (the cap top, see [`cap_ratio`]).
pub const ASCENT: f32 = 0.928;
pub const DESCENT: f32 = 0.244;
pub const CAP_TOP: f32 = 0.732;

/// Where `shrike.ui.text`'s `y` goes so `size_px` text sits in a CSS line box
/// `line_h` tall that starts at `top`: half-leading above the ascent, then
/// the gap down to the cap top. The UI kit's `textTop` is this formula.
pub fn line_text_top(top: f32, size_px: f32, line_h: f32) -> f32 {
    top + (line_h - (ASCENT + DESCENT) * size_px) / 2.0 + (ASCENT - CAP_TOP) * size_px
}

/// Width in pixels of `text` at `size_px` in `style`: the same advances the
/// rasterizer moves the pen by.
pub fn measure(style: Style, text: &str, size_px: f32) -> f32 {
    text.chars().map(|c| advance(style, c as u32, size_px)).sum()
}

/// Pixels the pen moves on for `code` at `size_px` in `style`.
pub fn advance(style: Style, code: u32, size_px: f32) -> f32 {
    // Layout asks for the same advances thousands of times (every character of
    // every line, in every measure pass): memoized per (style, size, char).
    let q = quantize(size_px);
    let key = ((style.code() as u64) << 60) | (((q * 4.0) as u64) << 32) | code as u64;
    if let Ok(map) = advance_cache().lock() {
        if let Some(v) = map.get(&key) {
            return *v;
        }
    }
    let v = advance_uncached(style, code, size_px);
    if let Ok(mut map) = advance_cache().lock() {
        if map.len() >= 1 << 16 {
            map.clear();
        }
        map.insert(key, v);
    }
    v
}

fn advance_cache() -> &'static Mutex<HashMap<u64, f32>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, f32>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn advance_uncached(style: Style, code: u32, size_px: f32) -> f32 {
    let Some(ch) = char::from_u32(code) else { return 0.0 };
    let Some(font) = face_for(style, ch) else { return 0.0 };
    let id = font.glyph_id(ch);
    if id.0 == 0 {
        return 0.0;
    }
    font.as_scaled(scale(font, style, quantize(size_px))).h_advance(id)
}

/// The coverage mask of `code` at `size_px` in `style`, rasterized on first
/// use and cached.
pub fn glyph(style: Style, code: u32, size_px: f32) -> Option<Arc<Glyph>> {
    if !size_px.is_finite() || size_px <= 0.0 {
        return None;
    }
    let q = quantize(size_px);
    let key = (style.code(), (q * 4.0) as u32, code);
    let cache = cache();
    if let Ok(map) = cache.lock() {
        if let Some(g) = map.get(&key) {
            return Some(g.clone());
        }
    }
    let g = Arc::new(raster_glyph(style, code, q)?);
    if let Ok(mut map) = cache.lock() {
        map.insert(key, g.clone());
    }
    Some(g)
}

/// Sizes are rounded to a quarter of a pixel so the cache has few entries.
fn quantize(size_px: f32) -> f32 {
    ((size_px * 4.0).round().max(1.0)) / 4.0
}

/// `size` is the em size in pixels; ab_glyph scales by the font's line height,
/// so convert (HarmonyOS Sans: upem 1000, height 1120).
fn scale(font: &FontRef<'static>, style: Style, size: f32) -> PxScale {
    let em = font.units_per_em().unwrap_or(1000.0);
    let k = size / em * font.height_unscaled();
    PxScale {
        x: k * style.condense(),
        y: k,
    }
}

fn face(style: Style) -> Option<&'static FontRef<'static>> {
    static FACES: OnceLock<Option<[FontRef<'static>; 3]>> = OnceLock::new();
    let faces = FACES.get_or_init(|| {
        let plain = FontRef::try_from_slice(FONT_BYTES).ok()?;
        let mut bold = plain.clone();
        bold.set_variation(b"wght", 700.0);
        Some([plain.clone(), bold, plain])
    });
    faces.as_ref().map(|f| &f[style.code() as usize])
}

fn cache() -> &'static Mutex<HashMap<(u8, u32, u32), Arc<Glyph>>> {
    static CACHE: OnceLock<Mutex<HashMap<(u8, u32, u32), Arc<Glyph>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn raster_glyph(style: Style, code: u32, size: f32) -> Option<Glyph> {
    let ch = char::from_u32(code)?;
    let font = face_for(style, ch)?;
    let id = font.glyph_id(ch);
    if id.0 == 0 {
        return None;
    }
    let scale = scale(font, style, size);
    let scaled = font.as_scaled(scale);
    let advance = scaled.h_advance(id);
    let outlined = scaled.outline_glyph(ab_glyph::Glyph { id, scale, position: ab_glyph::point(0.0, 0.0) })?;
    let bounds = outlined.px_bounds();
    let w = bounds.width().round() as u32;
    let h = bounds.height().round() as u32;
    if w == 0 || h == 0 {
        return None;
    }
    let mut mask = vec![0u8; (w * h) as usize];
    outlined.draw(|x, y, coverage| {
        if x < w && y < h {
            mask[(y * w + x) as usize] = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
    Some(Glyph {
        w,
        h,
        xoff: bounds.min.x.round() as i32,
        yoff: bounds.min.y.round() as i32,
        advance,
        mask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(style: Style, ch: char) -> u32 {
        glyph(style, ch as u32, 32.0)
            .map(|g| g.mask.iter().map(|&b| b as u32).sum())
            .unwrap_or(0)
    }

    #[test]
    fn the_font_loads_and_measures() {
        // The 'H' outline reaches 732/1000 em (OS/2 says 700, the glyph overshoots).
        assert!((0.70..=0.74).contains(&cap_ratio()), "cap ratio {}", cap_ratio());
        assert!(advance(Style::Plain, 'A' as u32, 32.0) > 5.0);
        assert!(advance(Style::Plain, ' ' as u32, 32.0) > 0.0);
        // Old Italic: in neither the embedded face nor the CJK subset.
        assert_eq!(advance(Style::Plain, '\u{10300}' as u32, 32.0), 0.0);
        assert!(glyph(Style::Plain, ' ' as u32, 32.0).is_none());
        assert!(glyph(Style::Plain, 'A' as u32, 0.0).is_none());
    }

    #[test]
    fn the_cjk_fallback_is_loaded_from_the_package_asset_tier() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/shrike/textures/media/fonts/HarmonyOS_Sans_SC.ttf");
        if !path.is_file() {
            return; // the subset is not in this checkout: skip
        }
        assert!(load_fallback(&path), "the SC subset parses");
        assert!(has_fallback());
        assert!(advance(Style::Plain, '中' as u32, 32.0) > 20.0, "CJK glyph has an advance");
        assert!(advance(Style::Bold, '中' as u32, 32.0) > 20.0, "bold CJK too");
        let g = glyph(Style::Plain, '中' as u32, 32.0).expect("a rasterized CJK glyph");
        assert!(g.w >= 16 && g.h >= 16, "{}x{}", g.w, g.h);
        assert!(g.mask.iter().any(|&b| b > 128), "the mask has ink");
        // ASCII still comes from the embedded face.
        assert!(advance(Style::Plain, 'A' as u32, 32.0) > 5.0);
        // and a char in neither face stays empty.
        assert_eq!(advance(Style::Plain, '\u{10300}' as u32, 32.0), 0.0);
    }

    #[test]
    fn bold_is_the_heavier_instance_and_condensed_is_narrower() {
        assert!(ink(Style::Bold, 'A') > ink(Style::Plain, 'A'));
        assert!(advance(Style::Condensed, 'A' as u32, 32.0) < advance(Style::Plain, 'A' as u32, 32.0));
    }

    #[test]
    fn a_glyph_mask_is_cached_by_style_size_and_code() {
        let a = glyph(Style::Plain, 'A' as u32, 32.0).unwrap();
        let b = glyph(Style::Plain, 'A' as u32, 32.1).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let c = glyph(Style::Bold, 'A' as u32, 32.0).unwrap();
        assert!(!Arc::ptr_eq(&a, &c));
    }
}
