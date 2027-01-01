//! Asset lookup and image ops for extensions: where `assets/` files resolve
//! from, and the `shrike.ui.videoFrame` / `shrike.ui.picture` draws.

use super::*;

/// Where the next ui op goes: the phone display while an app draws its
/// screen, otherwise the overlay frame.
pub(super) fn target(ui: &SharedUi, phone: &Arc<PhoneShared>) -> SharedUi {
    if phone.is_drawing() {
        phone.glass.clone()
    } else {
        ui.clone()
    }
}

/// Resolve `file` from the running extension's `assets/` folder: the package's
/// `extensions/<id>/assets/<file>`, then `<id>/<file>`, then the extensions
/// dir itself, then the package's top-level `assets/`, then `textures/media/`.
///
/// `textures/media/<file>` is where the big files (video clips, songs, frame
/// files) live: the host caps the package's core payload (scripts, assets,
/// plugins, everything else) at 32 MiB, while the top-level asset-subsystem
/// directories `stream/ textures/ patches/ overrides/` get 2 GiB. The
/// `textures/` scanner only reads `*.dgtex`, so other files there are inert.
pub(super) fn resolve_asset(shared: &Shared, file: &str) -> Option<std::path::PathBuf> {
    resolve_asset_in(shared.ext_dir.as_ref()?, &shared.cur_ext, file)
}

/// [`resolve_asset`] without the runtime state: `root` is the package's
/// `extensions/` folder, `cur_ext` the running extension (or `phone:<app>`).
/// SRK modules resolve their files through the same rules.
pub fn resolve_asset_in(
    root: &std::path::Path,
    cur_ext: &str,
    file: &str,
) -> Option<std::path::PathBuf> {
    // An absolute path is taken as it is: `shrike.http` reports saved files as
    // absolute paths in the package's cache folder (`textures/media/cache`).
    if std::path::Path::new(file).is_absolute() && std::path::Path::new(file).is_file() {
        return Some(std::path::PathBuf::from(file));
    }
    let rel = file.trim_start_matches(['/', '\\']);
    let ext = cur_ext.trim_start_matches("phone:");
    let mut candidates = vec![
        root.join(ext).join("assets").join(rel),
        root.join(ext).join(rel),
        root.join(rel),
    ];
    if let Some(parent) = root.parent() {
        candidates.push(parent.join("assets").join(rel));
        candidates.push(parent.join("textures").join("media").join(rel));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// `shrike.ui.videoFrame(id, ...)`: draw the video's current frame, expanding
/// and uploading it only when the frame changed.
pub(super) fn draw_video_image(
    ui: &SharedUi,
    phone: &Arc<PhoneShared>,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    alpha: f32,
) {
    let mut videos = phone.videos.lock().unwrap_or_else(|e| e.into_inner());
    let Some(v) = videos.get_mut(id) else {
        return;
    };
    let frame = v.frame();
    let img = crate::video::image_id(id);
    if v.expand(frame) {
        let (iw, ih) = (v.width, v.height);
        let rgba = v.pixels().to_vec();
        let target = target(ui, phone);
        let mut f = target.lock().unwrap_or_else(|e| e.into_inner());
        // A video layer: the host uploads the frame as its own game picture
        // over the screen picture, so the chrome around the video does not go
        // up with every frame.
        f.upload_video_image(img, iw, ih, rgba);
        v.set_uploaded(frame);
    }
    let target = target(ui, phone);
    let mut f = target.lock().unwrap_or_else(|e| e.into_inner());
    f.image(img, x, y, w, h, Color::rgba(alpha, alpha, alpha, alpha));
}

/// `shrike.ui.picture(id, file, ...)`: a picture file (png/jpg/... through
/// Windows WIC) is decoded into the display's image list under `id` once per
/// file change, then drawn as an ordinary image op. False when the file was
/// not found or could not be decoded (nothing was drawn).
pub(super) fn draw_picture_image(
    ui: &SharedUi,
    phone: &Arc<PhoneShared>,
    shared: &std::rc::Rc<std::cell::RefCell<Shared>>,
    id: &str,
    file: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    alpha: f32,
    max_side: u32,
) -> bool {
    let target = target(ui, phone);
    let mut f = target.lock().unwrap_or_else(|e| e.into_inner());
    picture_into(&mut f, shared, id, file, x, y, w, h, alpha, max_side)
}

/// The body of `shrike.ui.picture` for a caller that already holds the frame
/// lock (the `shrike.ui.batch` decoder draws an `<img>` node this way).
#[allow(clippy::too_many_arguments)]
pub(super) fn picture_into(
    frame: &mut crate::ui::UiFrame,
    shared: &std::rc::Rc<std::cell::RefCell<Shared>>,
    id: &str,
    file: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    alpha: f32,
    max_side: u32,
) -> bool {
    let Some(path) = resolve_asset(&shared.borrow(), file) else {
        return false;
    };
    let meta = std::fs::metadata(&path).ok();
    let stamp = PictureStamp {
        path: path.to_string_lossy().into_owned(),
        len: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        modified: meta.as_ref().and_then(|m| m.modified().ok()),
    };
    let img = crate::video::image_id(id);
    let stale = shared
        .borrow()
        .pictures
        .get(id)
        .map(|s| s != &stamp)
        .unwrap_or(true);
    if stale {
        // A cap of 0 means "the caller had no preference": 512 keeps an album
        // cover from sitting in the image list at poster size.
        let cap = if max_side == 0 { 512 } else { max_side };
        match crate::media::picture::decode_rgba(&path, cap) {
            Ok((pw, ph, rgba)) => {
                frame.upload_image(img, pw, ph, rgba);
                shared.borrow_mut().pictures.insert(id.to_string(), stamp);
            }
            Err(e) => {
                // Remember the failed file too so it is not retried every tick.
                let mut s = shared.borrow_mut();
                s.pictures.insert(id.to_string(), stamp);
                s.logs.push(format!("picture {file}: {e}"));
                return false;
            }
        }
    }
    frame.image(img, x, y, w, h, Color::rgba(alpha, alpha, alpha, alpha));
    true
}
