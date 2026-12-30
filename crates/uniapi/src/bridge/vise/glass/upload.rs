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
    /// Upload the screen picture. `self.pixels` is the ONE canonical raster
    /// buffer: it must always hold exactly what the last uploaded picture
    /// shows — the partial repaint path repaints only a region and relies on
    /// the rest of this buffer being the previous frame. (A swap double
    /// buffer here broke that invariant and put old-frame ghosts all over
    /// the glass; the dedup reference is therefore a copy, one 3.3 MiB
    /// memcpy per upload, never a buffer swap.) Identical frames never
    /// reach this call through the frame hash; the byte compare below keeps
    /// the rarer case — a changed draw list that rasterizes to the same
    /// pixels — from uploading.
    pub(super) fn upload_frame(&mut self, host: &ViseHost) {
        if !self.fresh
            && self.picture_key.is_some()
            && self.uploaded.len() == self.pixels.len()
            && self.uploaded == self.pixels
        {
            // A changed draw list that rasterizes to the same pixels: the
            // frame hash moved but the picture did not. prev_cmds already
            // tracks this list (its pixels are identical), so the next diff
            // stays correct.
            return;
        }
        self.fresh = false;
        let pixels = std::mem::take(&mut self.pixels);
        let uploaded_key = self.upload_picture(GLASS_PICTURE, GLASS_W, GLASS_H, &pixels);
        self.pixels = pixels;
        match uploaded_key {
            Some(key) => {
                self.picture_key = Some(key);
                self.last_upload = Some(Instant::now());
                self.uploads = self.uploads.saturating_add(1);
                self.uploaded.clear();
                self.uploaded.extend_from_slice(&self.pixels);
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
    /// in place, and the key comes back the same). The change signal is the
    /// layer's own serial (`ImageUpload::serial` — one advancing video never
    /// forces another up): while every serial and rect is unchanged the
    /// sprite list is reused as is, which is what lets a 60 fps video
    /// advance free of the screen picture's rate limit. This deliberately
    /// does not touch `last_upload`: that slot belongs to the (large)
    /// screen picture.
    pub(super) fn upload_video_layers(&mut self, host: &ViseHost, layers: &[raster::VideoLayer]) {
        if layers.is_empty() {
            self.video_sprites.clear();
            return;
        }
        // Fast path: every layer's serial and rect matches the last upload
        // in the same order — keep the recorded sprite list untouched.
        let all_unchanged = layers.len() == self.video_sprites.len()
            && layers.iter().zip(self.video_sprites.iter()).all(|(l, (id, _, _, x, y, w, h))| {
                let (lx, ly, lw, lh) = video_rect(l);
                l.image_id == *id && l.serial == self.video_state.get(id).map(|(s, ..)| *s).unwrap_or(0)
                    && (*x, *y, *w, *h) == (lx, ly, lw, lh)
            });
        if all_unchanged {
            return;
        }
        let mut sprites = Vec::with_capacity(layers.len());
        for layer in layers {
            let (x, y, w, h) = video_rect(layer);
            if w == 0 || h == 0 || layer.rgba.is_empty() {
                continue;
            }
            if let Some((serial, (rx, ry, rw, rh), key, name)) = self.video_state.get(&layer.image_id) {
                if *serial == layer.serial && (*rx, *ry, *rw, *rh) == (x, y, w, h) {
                    // Unchanged: keep drawing the picture already uploaded.
                    sprites.push((layer.image_id, *key, name.clone(), x, y, w, h));
                    continue;
                }
            }
            let name = video_picture_name(layer.image_id);
            match self.upload_picture(&name, layer.width, layer.height, &layer.rgba) {
                Some(key) => {
                    self.video_state.insert(
                        layer.image_id,
                        (layer.serial, (x, y, w, h), key, name.clone()),
                    );
                    self.video_uploads = self.video_uploads.saturating_add(1);
                    self.video_last_serial = layer.serial;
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
