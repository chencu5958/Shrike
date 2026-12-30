//! Decoding image files to RGBA8 for `shrike.ui.picture(id, path, ...)`.
//!
//! On Windows the pixels come from the Windows Imaging Component (WIC), so
//! every codec the system has (JPEG, PNG, GIF, BMP, WebP if installed…) works
//! without a decoder in the tree. The picture is downscaled to `max_side`
//! (our own RGBA box filter) so a 1000 px album cover does not sit in the
//! image list at full size.
//!
//! The scaling is deliberately not WIC's `IWICBitmapScaler`: asked for
//! `32bppRGBA` it hands back BGRA pixels (red and blue swapped — blue icons
//! came out orange), so the scaler is never used. WIC only converts the
//! frame to RGBA at its own size, which is right; scaling happens on those
//! RGBA bytes with [`downscale_rgba`].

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
        frame_to_rgba(&factory, &frame, max_side)
    }
}

/// Decode an in-memory image file (PNG, JPEG, ...) into (width, height, RGBA8),
/// scaled down to `max_side` exactly like [`decode_rgba`]. Used for the logo
/// embedded in the binaries.
#[cfg(windows)]
pub fn decode_rgba_bytes(
    bytes: &[u8],
    max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::*;

    if bytes.is_empty() {
        return Err("empty image".to_string());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("WIC stream: {e}"))?;
        let mut written = 0u32;
        stream
            .Write(bytes.as_ptr() as *const core::ffi::c_void, bytes.len() as u32, Some(&mut written))
            .ok()
            .map_err(|e| format!("WIC stream write: {e}"))?;
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("WIC stream seek: {e}"))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("image decoder: {e}"))?;
        let frame = decoder.GetFrame(0).map_err(|e| format!("image frame: {e}"))?;
        frame_to_rgba(&factory, &frame, max_side)
    }
}

/// The shared tail of both decoders: the frame converted to RGBA8, scaled
/// down to `max_side` when it is larger.
#[cfg(windows)]
fn frame_to_rgba(
    factory: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode,
    max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    use windows::Win32::Graphics::Imaging::*;

    unsafe {
    let mut src_w = 0u32;
    let mut src_h = 0u32;
    frame.GetSize(&mut src_w, &mut src_h).map_err(|e| format!("image size: {e}"))?;
    if src_w == 0 || src_h == 0 {
        return Err("empty image".to_string());
    }

    let converter = factory.CreateFormatConverter().map_err(|e| format!("WIC converter: {e}"))?;
    converter
        .Initialize(
            frame,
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

    let stride = src_w * 4;
    let mut rgba = vec![0u8; (stride * src_h) as usize];
    converter
        .CopyPixels(std::ptr::null(), stride, &mut rgba)
        .map_err(|e| format!("image pixels: {e}"))?;
    if (out_w, out_h) != (src_w, src_h) {
        rgba = downscale_rgba(&rgba, src_w, src_h, out_w, out_h);
    }
    Ok((out_w, out_h, rgba))
    }
}

/// Shrink an RGBA8 image to `dw` x `dh` with a box filter: every target
/// pixel is the average of the source pixels under it, averaged on
/// premultiplied alpha so transparent edges do not bleed their colour.
/// Channels stay in place (no red/blue swap).
pub fn downscale_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return out;
    }
    let fx = sw as f64 / dw as f64;
    let fy = sh as f64 / dh as f64;
    for y in 0..dh {
        let y0 = ((y as f64 * fy).floor() as u32).min(sh - 1);
        let y1 = (((y + 1) as f64 * fy).ceil() as u32).clamp(y0 + 1, sh);
        for x in 0..dw {
            let x0 = ((x as f64 * fx).floor() as u32).min(sw - 1);
            let x1 = (((x + 1) as f64 * fx).ceil() as u32).clamp(x0 + 1, sw);
            let mut acc = [0f64; 4];
            let mut n = 0f64;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = ((yy as usize) * (sw as usize) + xx as usize) * 4;
                    if i + 3 >= src.len() {
                        continue;
                    }
                    let a = src[i + 3] as f64;
                    acc[0] += src[i] as f64 * a;
                    acc[1] += src[i + 1] as f64 * a;
                    acc[2] += src[i + 2] as f64 * a;
                    acc[3] += a;
                    n += 1.0;
                }
            }
            let o = ((y as usize) * (dw as usize) + x as usize) * 4;
            if n > 0.0 && acc[3] > 0.0 {
                out[o] = (acc[0] / acc[3] + 0.5) as u8;
                out[o + 1] = (acc[1] / acc[3] + 0.5) as u8;
                out[o + 2] = (acc[2] / acc[3] + 0.5) as u8;
                out[o + 3] = (acc[3] / n + 0.5) as u8;
            }
        }
    }
    out
}

#[cfg(not(windows))]
pub fn decode_rgba(
    _path: &std::path::Path,
    _max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    Err("image decoding is only implemented on Windows".to_string())
}

#[cfg(not(windows))]
pub fn decode_rgba_bytes(
    _bytes: &[u8],
    _max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    Err("image decoding is only implemented on Windows".to_string())
}

/// How the dev stream encodes a frame image for the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeAs {
    /// Lossless, alpha kept (`image/png`).
    Png,
    /// Lossy, no alpha (`image/jpeg`), quality 1..100.
    Jpeg(u8),
}

/// Encode RGBA8 pixels as PNG or JPEG bytes (in memory). On Windows the
/// Windows Imaging Component does it, the same way [`decode_rgba`] uses it.
/// `rgba` must be `width * height * 4` bytes.
#[cfg(windows)]
pub fn encode_rgba(
    as_: EncodeAs,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, String> {
    use windows::core::{GUID, PWSTR};
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
    };
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Ole::PROPBAG2_TYPE_DATA;
    use windows::Win32::System::Variant::{
        VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_EMPTY, VT_R4,
    };

    if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
        return Err("bad image size".to_string());
    }
    let (container, pixel_format) = match as_ {
        EncodeAs::Png => (GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA),
        EncodeAs::Jpeg(_) => (GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR),
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {e}"))?;
        // Source pixels (RGBA) converted to the layout the encoder takes
        // (BGRA for PNG with alpha, BGR for JPEG).
        let bitmap = factory
            .CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat32bppRGBA, width * 4, rgba)
            .map_err(|e| format!("WIC bitmap: {e}"))?;
        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("WIC converter: {e}"))?;
        converter
            .Initialize(
                &bitmap,
                &pixel_format,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC pixel format: {e}"))?;

        // The encoded file lands in an in-memory stream (HGLOBAL).
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("WIC stream: {e}"))?;
        let encoder = factory
            .CreateEncoder(&container, std::ptr::null())
            .map_err(|e| format!("WIC encoder: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC encoder init: {e}"))?;
        let mut frame_out: Option<IWICBitmapFrameEncode> = None;
        let mut options: Option<IPropertyBag2> = None;
        encoder
            .CreateNewFrame(&mut frame_out, &mut options)
            .map_err(|e| format!("WIC frame: {e}"))?;
        let frame = frame_out.ok_or("WIC returned no frame")?;
        if let Some(bag) = &options {
            if let EncodeAs::Jpeg(quality) = as_ {
                let name: Vec<u16> = "ImageQuality"
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let prop = PROPBAG2 {
                    dwType: PROPBAG2_TYPE_DATA.0 as u32,
                    vt: VT_EMPTY,
                    cfType: 0,
                    dwHint: 0,
                    pstrName: PWSTR(name.as_ptr() as *mut u16),
                    clsid: GUID::zeroed(),
                };
                // The WIC JPEG encoder's ImageQuality is a VT_R4 in 0..1.
                let value = VARIANT {
                    Anonymous: VARIANT_0 {
                        Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                            vt: VT_R4,
                            wReserved1: 0,
                            wReserved2: 0,
                            wReserved3: 0,
                            Anonymous: VARIANT_0_0_0 {
                                fltVal: quality.clamp(1, 100) as f32 / 100.0,
                            },
                        }),
                    },
                };
                bag.Write(1, &prop, &value)
                    .map_err(|e| format!("WIC quality option: {e}"))?;
            }
            frame
                .Initialize(bag)
                .map_err(|e| format!("WIC frame options: {e}"))?;
        }
        frame.SetSize(width, height).map_err(|e| format!("WIC size: {e}"))?;
        let mut fmt = pixel_format;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("WIC encoder format: {e}"))?;
        frame
            .WriteSource(&converter, std::ptr::null())
            .map_err(|e| format!("WIC write: {e}"))?;
        frame.Commit().map_err(|e| format!("WIC frame commit: {e}"))?;
        encoder.Commit().map_err(|e| format!("WIC encoder commit: {e}"))?;

        let mut size = 0u64;
        stream
            .Seek(0, STREAM_SEEK_CUR, Some(&mut size))
            .map_err(|e| format!("WIC stream size: {e}"))?;
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("WIC stream seek: {e}"))?;
        let mut out = vec![0u8; size as usize];
        let mut read = 0u32;
        stream
            .Read(out.as_mut_ptr() as *mut core::ffi::c_void, size as u32, Some(&mut read))
            .ok()
            .map_err(|e| format!("WIC stream read: {e}"))?;
        out.truncate(read as usize);
        Ok(out)
    }
}

#[cfg(not(windows))]
pub fn encode_rgba(
    _as: EncodeAs,
    _width: u32,
    _height: u32,
    _rgba: &[u8],
) -> Result<Vec<u8>, String> {
    Err("image encoding is only implemented on Windows".to_string())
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
        // Scaling keeps the channel order: the red corner stays red-dominant
        // (a swapped red/blue made every scaled picture come out wrong).
        assert_eq!(&px[0..4], &[255, 191, 191, 255], "top-left stays red");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downscaling_keeps_channels_and_averages_on_alpha() {
        // 2x2 -> 1x1: opaque blue, transparent red, transparent green, white.
        // The transparent pixels contribute nothing (premultiplied average):
        // red/green are the white's share only, blue stays full, alpha is
        // the mean of 255, 0, 0, 255.
        let src = [0u8, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255, 255, 255, 255];
        let out = downscale_rgba(&src, 2, 2, 1, 1);
        assert_eq!(out, vec![128, 128, 255, 128], "blue stays blue: {out:?}");
        // Non-square: 4x1 -> 2x1, each half averaged separately.
        let row = [255u8, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255];
        assert_eq!(downscale_rgba(&row, 4, 1, 2, 1), vec![255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let p = std::path::Path::new("no-such-picture-file.png");
        assert!(decode_rgba(p, 0).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn encodes_png_and_jpeg_and_decodes_them_back() {
        // 32 x 32: a left-to-right gradient, one half-transparent corner.
        let (w, h) = (32u32, 32u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                px[o] = (x * 8) as u8;
                px[o + 1] = 64;
                px[o + 2] = (255 - x * 8) as u8;
                px[o + 3] = if x == 0 && y == 0 { 128 } else { 255 };
            }
        }
        let dir =
            std::env::temp_dir().join(format!("shrike-picture-enc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // PNG: lossless, alpha kept.
        let png = encode_rgba(EncodeAs::Png, w, h, &px).unwrap();
        assert_eq!(&png[0..4], &[137, 80, 78, 71], "PNG signature");
        let path = dir.join("enc.png");
        std::fs::write(&path, &png).unwrap();
        let (dw, dh, back) = decode_rgba(&path, 0).unwrap();
        assert_eq!((dw, dh), (w, h));
        assert_eq!(back, px, "the PNG round trip is exact");

        // JPEG: far smaller than the raw pixels, same size back.
        let jpg = encode_rgba(EncodeAs::Jpeg(80), w, h, &px).unwrap();
        assert!(
            jpg.len() < px.len() / 2,
            "jpeg {} bytes vs raw {}",
            jpg.len(),
            px.len()
        );
        assert_eq!(&jpg[0..2], &[0xFF, 0xD8], "JPEG start marker");
        let path = dir.join("enc.jpg");
        std::fs::write(&path, &jpg).unwrap();
        let (dw, dh, back) = decode_rgba(&path, 0).unwrap();
        assert_eq!((dw, dh), (w, h));
        let mid = ((16 * w + 16) * 4) as usize;
        assert!((back[mid + 1] as i32 - 64).abs() <= 12, "green channel: {}", back[mid + 1]);
        assert!(back[mid + 3] == 255, "JPEG has no alpha: opaque");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
