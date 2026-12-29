//! Screen uploads: the whole glass as one game picture (`picture_rgba`).

use super::*;

impl PhoneDisplay {
    fn upload_picture(&mut self, name: &str, w: u32, h: u32, pixels: &[u8]) -> Option<u64> {
        match &self.picture_upload {
            Some(upload) => upload(name, w, h, pixels),
            None => gameui().and_then(|ui| ui.picture_rgba(name, w, h, pixels)),
        }
    }

    /// Upload the whole screen as one picture (`GLASS_PICTURE`). The host
    /// replaces the texture of that name, so the frame on the glass changes in
    /// one step. A frame whose pixels are the last upload's (the draw list
    /// changed, the picture did not) is skipped; the first frame of an opening
    /// (`fresh`) always goes up.
    pub(super) fn upload_frame(&mut self, host: &ViseHost) {
        if !self.fresh
            && self.picture_key.is_some()
            && self.uploaded.len() == self.pixels.len()
            && self.uploaded == self.pixels
        {
            return;
        }
        self.fresh = false;
        let pixels = std::mem::take(&mut self.pixels);
        let uploaded = self.upload_picture(GLASS_PICTURE, GLASS_W, GLASS_H, &pixels);
        self.pixels = pixels;
        match uploaded {
            Some(key) => {
                self.picture_key = Some(key);
                self.last_upload = Some(Instant::now());
                self.uploaded.extend_from_slice(&self.pixels);
                self.uploads = self.uploads.saturating_add(1);
                self.told_budget = false;
                self.over_budget_run = 0;
            }
            None => self.note_picture_failed(host),
        }
    }

    fn note_picture_failed(&mut self, host: &ViseHost) {
        self.picture_failed = true;
        if !self.told_picture {
            self.told_picture = true;
            host.log(
                VISE_LOG_INFO,
                "phone display: the host refused the screen picture (picture_rgba): using the UI kit atlas sprites instead",
            );
        }
    }

    /// Upload the frame's video layers as their own pictures and record the
    /// sprites to draw over the screen picture. Each layer uploads under a
    /// name derived from its image id (VISE replaces that picture's texture
    /// in place, and the key comes back the same), so a video frame that
    /// changed only its pixels goes up as that one small picture while the
    /// screen picture keeps its previous content.
    pub(super) fn upload_video_layers(&mut self, host: &ViseHost, layers: &[raster::VideoLayer]) {
        if layers.is_empty() {
            self.video_sprites.clear();
            return;
        }
        let mut sprites = Vec::with_capacity(layers.len());
        for layer in layers {
            let (x, y, w, h) = video_rect(layer);
            if w == 0 || h == 0 || layer.rgba.is_empty() {
                continue;
            }
            let pixel_hash = video_pixel_hash(&layer.rgba);
            let unchanged = match self.video_state.get(&layer.image_id) {
                // (pixel hash, rect..., picture key) of the last upload.
                Some(&(h0, rx, ry, rw, rh, _)) => {
                    h0 == pixel_hash && (rx, ry, rw, rh) == (x, y, w, h)
                }
                None => false,
            };
            if unchanged {
                // Unchanged: keep drawing the picture we already uploaded.
                let key = self.video_state[&layer.image_id].5;
                let name = video_picture_name(layer.image_id);
                sprites.push((layer.image_id, key, name, x, y, w, h));
                continue;
            }
            let name = video_picture_name(layer.image_id);
            match self.upload_picture(&name, layer.width, layer.height, &layer.rgba) {
                Some(key) => {
                    self.video_state
                        .insert(layer.image_id, (pixel_hash, x, y, w, h, key));
                    self.last_upload = Some(Instant::now());
                    sprites.push((layer.image_id, key, name, x, y, w, h));
                }
                None => {
                    // The host refused a picture: the whole picture path is
                    // broken this session (the atlas fallback takes over).
                    self.note_picture_failed(host);
                    return;
                }
            }
        }
        self.video_sprites = sprites;
    }
}

/// The game picture name of a video layer (`upload_video_layers`): stable per
/// image id, so the same picture slot is reused instead of growing the
/// picture table.
pub(super) fn video_picture_name(image_id: u64) -> String {
    format!("shrike-video-{image_id:016x}")
}
