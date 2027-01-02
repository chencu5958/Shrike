//! Tiles of the game phone's home grid: registration and launches.

use super::*;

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
    /// The RGBA8 icon the extension supplied (`None`: the generated one).
    icon: Option<shrike_core::phone::TileIcon>,
    /// The host picture key of the uploaded icon, once the tile was added.
    icon_key: Option<u64>,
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
    /// `icon` is the RGBA8 icon to show on it (`None`: the generated one).
    pub fn add(&mut self, name: &str, label: &str, icon: Option<shrike_core::phone::TileIcon>) {
        if self.entries.iter().any(|e| e.name == name) {
            return;
        }
        self.entries.push(TileEntry {
            name: name.to_string(),
            label: label.to_string(),
            icon,
            icon_key: None,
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
            let own_icon = self.entries[i].icon.clone();
            let added = gameui().and_then(|ui| {
                let key = match own_icon {
                    // The extension's own icon (`shrike.phone.app` `{ icon }`):
                    // one picture per tile, uploaded when the tile is added.
                    Some(icon) => ui.picture_rgba(
                        &format!("shrike_tile_icon_{}", self.entries[i].name),
                        icon.width,
                        icon.height,
                        &icon.rgba,
                    )?,
                    None => match self.icon {
                        Some(key) => key,
                        None => {
                            let key = ui.picture_rgba(
                                "shrike_tile_icon",
                                shrike_core::media::logo::ICON_SIZE,
                                shrike_core::media::logo::ICON_SIZE,
                                &shrike_core::media::logo::logo_rgba(),
                            )?;
                            self.icon = Some(key);
                            key
                        }
                    },
                };
                self.entries[i].icon_key = Some(key);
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

    /// The uploaded host picture key of the tile `name`, when it has one.
    pub fn picture_for_name(&self, name: &str) -> Option<u64> {
        self.entries
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| e.icon_key)
    }

    /// The uploaded host picture key of the tile with the display `label`.
    /// A radio station registered under the same label (e.g. "Shrike Music")
    /// then shares the app's own icon on the wheel.
    pub fn picture_for_label(&self, label: &str) -> Option<u64> {
        self.entries
            .iter()
            .find(|e| e.label.eq_ignore_ascii_case(label))
            .and_then(|e| e.icon_key)
    }
}
