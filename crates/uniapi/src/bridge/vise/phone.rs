//! Phone home tile module: registers one tile on the game's phone home grid
//! (`vise_gameui_api_v1`) and reports taps back to the caller.
//!
//! This is pure translation - the tile's name, label and icon key are the
//! caller's. The tile is registered once the script thread is up (the Game UI
//! table is not published yet on the loader thread) and retried every two
//! seconds until the host accepts it. A tap is reported as a count from
//! [`PhoneTile::poll`]; opening the tile is up to the caller.

use super::host::{VISE_LOG_INFO, ViseHost};
use super::gameui::GameUi;
use shrike_core::media::logo;

const RETRY_SECS: f64 = 2.0;

pub struct PhoneTile {
    name: &'static str,
    label: &'static str,
    icon: &'static str,
    gameui: Option<GameUi>,
    tile_id: Option<u32>,
    clock: f64,
    retry_at: f64,
}

impl PhoneTile {
    /// `name` is the tile's id, `label` the text under it and `icon` the
    /// picture name the 64x64 generated icon is uploaded under.
    pub fn new(name: &'static str, label: &'static str, icon: &'static str) -> Self {
        Self {
            name,
            label,
            icon,
            gameui: None,
            tile_id: None,
            clock: 0.0,
            retry_at: 0.0,
        }
    }

    /// The host's id of the tile once `phone_app_add` accepted it.
    pub fn tile_id(&self) -> Option<u32> {
        self.tile_id
    }

    /// Advance the module clock by `dt` seconds, register the tile if needed
    /// and poll it. Returns how many times the tile was opened since the last
    /// poll (0 when nothing was opened or the tile is not registered yet).
    pub fn poll(&mut self, dt: f64, host: &ViseHost) -> u32 {
        self.clock += dt;

        if self.tile_id.is_none() && self.clock >= self.retry_at {
            self.retry_at = self.clock + RETRY_SECS;
            if self.gameui.is_none() {
                self.gameui = GameUi::acquire();
                if self.gameui.is_none() {
                    host.log(VISE_LOG_INFO, "gameui table not published yet");
                }
            }
            if let Some(ui) = &self.gameui {
                match ui.picture_rgba(
                    self.icon,
                    logo::ICON_SIZE,
                    logo::ICON_SIZE,
                    &logo::logo_rgba(),
                ) {
                    Some(key) => match ui.phone_app_add(self.name, self.label, key) {
                        Some(id) => {
                            self.tile_id = Some(id);
                            host.log(
                                VISE_LOG_INFO,
                                &format!("phone tile added: {} (id 0x{id:08X})", self.label),
                            );
                        }
                        None => host.log(
                            VISE_LOG_INFO,
                            &format!("phone tile not added yet: {}", self.label),
                        ),
                    },
                    None => host.log(VISE_LOG_INFO, "icon picture not created"),
                }
            }
        }

        if let (Some(ui), Some(id)) = (&self.gameui, self.tile_id) {
            if let Some(opened) = ui.phone_app_poll(id) {
                return opened;
            }
        }
        0
    }
}
