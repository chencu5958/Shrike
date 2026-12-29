//! Screen uploads: the whole glass as one game picture (`picture_rgba`).

use super::*;

impl PhoneDisplay {
    fn upload_picture(&mut self, name: &str, w: u32, h: u32, pixels: &[u8]) -> Option<u64> {
        match &self.picture_upload {
            Some(upload) => upload(pixels),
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
}
