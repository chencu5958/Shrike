//! Decoding image files to RGBA8 for `shrike.ui.picture(id, path, ...)`.
//!
//! On Windows the pixels come from the Windows Imaging Component (WIC), so
//! every codec the system has (JPEG, PNG, GIF, BMP, WebP if installed…) works
//! without a decoder in the tree. The picture is downscaled to `max_side`
//! (WIC's scaler) so a 1000 px album cover does not sit in the image list at
//! full size.

/// Decode `path` into (width, height, RGBA8). When `max_side` is not 0 and the
/// image is larger, it is scaled down keeping the aspect ratio.
#[cfg(windows)]
pub fn decode_rgba(
    path: &std::path::Path,
    max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    let wide: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    };

    unsafe {
        // WIC is in-proc COM; a thread that already chose another apartment
        // (the game's script thread) is fine as it is.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WIC factory: {e}"))?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("open image {}: {e}", path.display()))?;
        let frame = decoder.GetFrame(0).map_err(|e| format!("image frame: {e}"))?;
        let mut src_w = 0u32;
        let mut src_h = 0u32;
        frame.GetSize(&mut src_w, &mut src_h).map_err(|e| format!("image size: {e}"))?;
        if src_w == 0 || src_h == 0 {
            return Err("empty image".to_string());
        }

        let converter = factory.CreateFormatConverter().map_err(|e| format!("WIC converter: {e}"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("image format: {e}"))?;

        let (out_w, out_h) = if max_side > 0 && (src_w > max_side || src_h > max_side) {
            let scale = max_side as f64 / src_w.max(src_h) as f64;
            (
                ((src_w as f64 * scale).round() as u32).max(1),
                ((src_h as f64 * scale).round() as u32).max(1),
            )
        } else {
            (src_w, src_h)
        };

        let stride = out_w * 4;
        let mut rgba = vec![0u8; (stride * out_h) as usize];
        if (out_w, out_h) == (src_w, src_h) {
            converter
                .CopyPixels(std::ptr::null(), stride, &mut rgba)
                .map_err(|e| format!("image pixels: {e}"))?;
        } else {
            let scaler = factory.CreateBitmapScaler().map_err(|e| format!("WIC scaler: {e}"))?;
            scaler
                .Initialize(&converter, out_w, out_h, WICBitmapInterpolationModeLinear)
                .map_err(|e| format!("scale: {e}"))?;
            scaler
                .CopyPixels(std::ptr::null(), stride, &mut rgba)
                .map_err(|e| format!("image pixels: {e}"))?;
        }
        Ok((out_w, out_h, rgba))
    }
}

#[cfg(not(windows))]
pub fn decode_rgba(
    _path: &std::path::Path,
    _max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    Err("image decoding is only implemented on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A 4x4 PNG: (0,0) red, (3,0) green, (0,3) half-transparent blue, the rest white.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4, 8, 6,
        0, 0, 0, 169, 241, 158, 126, 0, 0, 0, 38, 73, 68, 65, 84, 120, 156, 77, 200, 65, 14, 0,
        32, 16, 131, 64, 218, 159, 251, 114, 204, 38, 106, 156, 27, 68, 16, 101, 132, 208, 27, 67,
        164, 175, 142, 38, 172, 127, 108, 175, 210, 8, 133, 49, 186, 237, 110, 0, 0, 0, 0, 73, 69,
        78, 68, 174, 66, 96, 130,
    ];

    #[cfg(windows)]
    #[test]
    fn decodes_a_png_to_rgba_and_can_scale_it_down() {
        let dir = std::env::temp_dir().join(format!("shrike-picture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dot.png");
        std::fs::write(&path, PNG).unwrap();
        let (w, h, px) = decode_rgba(&path, 0).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(&px[0..4], &[255, 0, 0, 255], "top-left is red");
        assert_eq!(&px[3 * 4..3 * 4 + 4], &[0, 255, 0, 255], "top-right is green");
        assert_eq!(&px[(3 * 4) * 4..(3 * 4) * 4 + 4], &[0, 0, 255, 128], "bottom-left is translucent blue");
        // Scaling: max side 2 -> 2x2.
        let (w, h, px) = decode_rgba(&path, 2).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(px.len(), 2 * 2 * 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let p = std::path::Path::new("no-such-picture-file.png");
        assert!(decode_rgba(p, 0).is_err());
    }
}
