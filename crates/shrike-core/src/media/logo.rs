//! The Shrike icon Core shows in its own UI: the toast badge (`Init OK`,
//! warnings, errors raised by Core) and the default tile of apps that bring no
//! icon of their own. The picture is the logo shipped under
//! `crates/shrike-common/assets/media/logo.png`, decoded once and scaled to
//! the 64x64 slot every host icon expects.

use std::sync::OnceLock;

/// Side of the icon in pixels: the toast badge and the phone tile icons are
/// 64x64 pictures.
pub const ICON_SIZE: u32 = 64;

/// The logo as RGBA8 at [`ICON_SIZE`] square (`ICON_SIZE * ICON_SIZE * 4`
/// bytes). Decoded on first use and cached.
pub fn logo_rgba() -> Vec<u8> {
    static ICON: OnceLock<Vec<u8>> = OnceLock::new();
    ICON.get_or_init(decode).clone()
}

fn decode() -> Vec<u8> {
    #[cfg(windows)]
    if let Ok((w, h, rgba)) =
        crate::media::picture::decode_rgba_bytes(shrike_common::assets::media::LOGO, ICON_SIZE)
    {
        if w == ICON_SIZE && h == ICON_SIZE {
            return rgba;
        }
    }
    // No image decoder (other platforms) or an unreadable asset: a flat dark
    // square, so the slots still get a well-formed picture.
    let mut px = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[26, 33, 51, 255]);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn logo_decodes_to_a_64x64_icon() {
        let icon = logo_rgba();
        assert_eq!(icon.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        // The real logo is a shaded hexagon on a transparent background: many
        // colours, some fully transparent and some fully opaque pixels. A flat
        // fallback (one colour) fails here.
        let colours: HashSet<[u8; 4]> =
            icon.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
        assert!(colours.len() > 16, "only {} colours", colours.len());
        assert!(icon.chunks_exact(4).any(|p| p[3] == 0), "no transparent pixel");
        assert!(icon.chunks_exact(4).any(|p| p[3] == 255), "no opaque pixel");
        // The hexagon in the middle is blue (41, 130, 229): red must stay the
        // small channel — a swapped red/blue would make the icon orange.
        let c = ((ICON_SIZE / 2 * ICON_SIZE + ICON_SIZE / 2) * 4) as usize;
        let (r, g, b, a) = (icon[c], icon[c + 1], icon[c + 2], icon[c + 3]);
        assert!(b > 180 && r < 90 && g > 90 && g < 180 && a == 255, "centre is {:?}, not blue", (r, g, b, a));
    }
}
