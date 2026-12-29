//! Tile bookkeeping for the phone home grid (`shrike.phone.app`) and the
//! 4 x 6 tile grid the dirty-rect upload works on.

use super::*;

/// The tile rectangle `(x, y, w, h)` of tile `i` in display pixels.
pub(super) fn tile_rect(i: usize) -> (u32, u32, u32, u32) {
    let col = (i % TILE_COLS) as u32;
    let row = (i / TILE_COLS) as u32;
    let x0 = col * GLASS_W / TILE_COLS as u32;
    let x1 = (col + 1) * GLASS_W / TILE_COLS as u32;
    let y0 = row * GLASS_H / TILE_ROWS as u32;
    let y1 = (row + 1) * GLASS_H / TILE_ROWS as u32;
    (x0, y0, x1 - x0, y1 - y0)
}

/// The picture name of tile `i` (its texture hash is `joaat` of this name).
pub(super) fn tile_name(i: usize) -> String {
    format!("{GLASS_PICTURE}_t{i}")
}

/// True when tile `i` of `pixels` differs from `uploaded` (or `uploaded` is
/// not a full screen yet).
pub(super) fn tile_differs(pixels: &[u8], uploaded: &[u8], i: usize) -> bool {
    let (tx, ty, tw, th) = tile_rect(i);
    if uploaded.len() != pixels.len() {
        return true;
    }
    for row in 0..th {
        let start = (((ty + row) * GLASS_W + tx) * 4) as usize;
        let end = start + (tw * 4) as usize;
        if pixels[start..end] != uploaded[start..end] {
            return true;
        }
    }
    false
}

/// A copy of tile `i`'s pixels from the full screen buffer.
pub(super) fn tile_slice(pixels: &[u8], i: usize) -> Vec<u8> {
    let (tx, ty, tw, th) = tile_rect(i);
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for row in 0..th {
        let start = (((ty + row) * GLASS_W + tx) * 4) as usize;
        out.extend_from_slice(&pixels[start..start + (tw * 4) as usize]);
    }
    out
}

/// Tile bookkeeping for the phone home grid: registration and launches.
///
/// Extensions ask for a tile by name (`shrike.phone.app`); the host's
/// `phone_app_add` may refuse until the phone home is up, so the request is
/// retried every couple of seconds. `phone_app_poll` counts launches; a poll
/// that fails means the tile was lost (the home was rebuilt), so the tile is
/// registered again.
pub struct Tiles {
    started: std::time::Instant,
    entries: Vec<TileEntry>,
    /// The picture key of the generated tile icon (one per session).
    icon: Option<u64>,
}

struct TileEntry {
    name: String,
    label: String,
    id: Option<u32>,
    retry_at: f64,
    /// Launches seen but not yet taken by the caller.
    taps: u32,
    /// Logged once when the tile could not be added.
    told: bool,
}

impl Tiles {
    pub fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            entries: Vec::new(),
            icon: None,
        }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Ask for a tile; `name` is the host-side id (letters, digits, `_`).
    pub fn add(&mut self, name: &str, label: &str) {
        if self.entries.iter().any(|e| e.name == name) {
            return;
        }
        self.entries.push(TileEntry {
            name: name.to_string(),
            label: label.to_string(),
            id: None,
            retry_at: 0.0,
            taps: 0,
            told: false,
        });
    }

    /// True once the tile of `name` is registered with the host.
    pub fn is_registered(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.name == name && e.id.is_some())
    }

    /// Register missing tiles and poll the registered ones; returns how many
    /// launches happened since the last call for the tile `name`.
    pub fn poll(&mut self, host: &ViseHost, name: &str) -> u32 {
        let now = self.now();
        let Some(i) = self.entries.iter().position(|e| e.name == name) else {
            return 0;
        };
        if self.entries[i].id.is_none() && now >= self.entries[i].retry_at {
            self.entries[i].retry_at = now + TILE_RETRY_S;
            let added = gameui().and_then(|ui| {
                let key = match self.icon {
                    Some(key) => key,
                    None => {
                        let key = ui.picture_rgba(
                            "shrike_tile_icon",
                            64,
                            64,
                            &crate::bridge::vise::gameui::generated_icon(),
                        )?;
                        self.icon = Some(key);
                        key
                    }
                };
                ui.phone_app_add(&self.entries[i].name, &self.entries[i].label, key)
            });
            match added {
                Some(id) => {
                    self.entries[i].id = Some(id);
                    host.log(
                        VISE_LOG_INFO,
                        &format!(
                            "phone tile added: {} (id 0x{id:08X})",
                            self.entries[i].label
                        ),
                    );
                }
                None => {
                    if !self.entries[i].told {
                        self.entries[i].told = true;
                        host.log(
                            VISE_LOG_INFO,
                            &format!("phone tile not added yet: {}", self.entries[i].label),
                        );
                    }
                }
            }
        }
        let entry = &mut self.entries[i];
        let Some(id) = entry.id else {
            return 0;
        };
        match gameui().and_then(|ui| ui.phone_app_poll(id)) {
            Some(opened) => {
                let total = entry.taps + opened;
                entry.taps = 0;
                total
            }
            None => {
                entry.id = None;
                entry.retry_at = now + TILE_RETRY_S;
                entry.told = false;
                0
            }
        }
    }
}

impl Default for Tiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tiles {
    /// (host-side name, tile id) of every tile the host accepted.
    pub fn ids(&self) -> Vec<(String, u32)> {
        self.entries
            .iter()
            .filter_map(|e| e.id.map(|id| (e.name.clone(), id)))
            .collect()
    }
}
