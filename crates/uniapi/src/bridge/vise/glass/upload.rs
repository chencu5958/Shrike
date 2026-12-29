//! Screen uploads: the whole glass as one game picture (`picture_rgba`), or
//! only the dirty tiles when the frame is mostly static.

use super::*;
use super::tiles::{tile_differs, tile_name, tile_rect, tile_slice};

impl PhoneDisplay {
    /// Upload whatever changed since the last upload: one full picture, or
    /// only the dirty tiles when the frame is mostly static. Every upload of
    /// a frame happens here, before the draw, so the tiles on the glass are
    /// always from the same frame.
    pub(super) fn upload_changed_frame(&mut self, host: &ViseHost) {
        if self.pixels.len() != (GLASS_W * GLASS_H * 4) as usize {
            return;
        }
        let mut dirty: Vec<usize> = Vec::new();
        for i in 0..TILE_COUNT {
            if tile_differs(&self.pixels, &self.uploaded, i) {
                dirty.push(i);
            }
        }
        if dirty.is_empty() {
            // The same pixels as the last upload: nothing to send. A draw list
            // can change without the picture changing.
            self.small_run = 0;
            self.told_budget = false;
            self.over_budget_run = 0;
            return;
        }
        if dirty.len() <= TILE_DIRTY_MAX {
            self.small_run = self.small_run.saturating_add(1);
            if self.tile_mode {
                if self.upload_tiles(host, &dirty) {
                    self.told_budget = false;
                    self.over_budget_run = 0;
                }
                return;
            }
            // A full picture switches to tiles only after a few small frames
            // in a row: a video (every frame changes everywhere) never does.
            if self.small_run >= TILE_ENTER_FRAMES {
                let all: Vec<usize> = (0..TILE_COUNT).collect();
                if self.upload_tiles(host, &all) {
                    self.tile_mode = true;
                    self.small_run = 0;
                    self.told_budget = false;
                    self.over_budget_run = 0;
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone display: switching to {}x{} tile uploads (only dirty tiles go up)",
                            TILE_COLS, TILE_ROWS
                        ),
                    );
                    return;
                }
            }
            self.upload_full(host);
        } else {
            // A frame that changes most of the screen: one full picture and
            // back to full mode (tiles would only add upload calls).
            self.small_run = 0;
            self.tile_mode = false;
            self.upload_full(host);
        }
    }

    fn upload_picture(&mut self, name: &str, w: u32, h: u32, pixels: &[u8]) -> Option<u64> {
        match &self.picture_upload {
            Some(upload) => upload(pixels),
            None => gameui().and_then(|ui| ui.picture_rgba(name, w, h, pixels)),
        }
    }

    /// Upload the whole screen as one picture (`GLASS_PICTURE`).
    pub(super) fn upload_full(&mut self, host: &ViseHost) {
        let pixels = std::mem::take(&mut self.pixels);
        let uploaded = self.upload_picture(GLASS_PICTURE, GLASS_W, GLASS_H, &pixels);
        self.pixels = pixels;
        match uploaded {
            Some(key) => {
                self.picture_key = Some(key);
                self.uploaded.clear();
                self.uploaded.extend_from_slice(&self.pixels);
                self.uploads = self.uploads.saturating_add(1);
                self.told_budget = false;
                self.over_budget_run = 0;
            }
            None => self.note_picture_failed(host),
        }
    }

    /// Upload the given tiles (`picture_rgba` per tile, named `_t<i>`). Either
    /// every tile goes up or none does (a refused picture falls back to the
    /// atlas path).
    fn upload_tiles(&mut self, host: &ViseHost, tiles: &[usize]) -> bool {
        if self.uploaded.len() != self.pixels.len() {
            self.uploaded.clear();
            self.uploaded.extend_from_slice(&self.pixels);
        }
        let mut staged: Vec<(usize, u64, Vec<u8>)> = Vec::with_capacity(tiles.len());
        for &i in tiles {
            let (_, _, tw, th) = tile_rect(i);
            let slice = tile_slice(&self.pixels, i);
            let name = tile_name(i);
            match self.upload_picture(&name, tw, th, &slice) {
                Some(key) => staged.push((i, key, slice)),
                None => {
                    self.note_picture_failed(host);
                    return false;
                }
            }
        }
        for (i, key, slice) in staged {
            let (tx, ty, tw, th) = tile_rect(i);
            self.tile_keys[i] = Some(key);
            for row in 0..th {
                let dst = (((ty + row) * GLASS_W + tx) * 4) as usize;
                let src = (row * tw * 4) as usize;
                self.uploaded[dst..dst + (tw * 4) as usize]
                    .copy_from_slice(&slice[src..src + (tw * 4) as usize]);
            }
            self.uploads = self.uploads.saturating_add(1);
        }
        true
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
