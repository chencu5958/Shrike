//! Logs the game phone's focus state when it changes.

use super::*;

/// Logs the game phone's focus state when it changes: which tile the home has
/// focused and whether VISE treats it as one of our apps (`kind=1`) or as a
/// stock tile (`kind=3`), so a label or a launch that never arrives can be
/// traced from `vise.log`.
#[derive(Default)]
pub struct PhoneDebug {
    last: String,
    next_at: f64,
}

impl PhoneDebug {
    pub fn tick(&mut self, host: &ViseHost, now: f64) {
        if now < self.next_at {
            return;
        }
        self.next_at = now + 0.25;
        let Some(ui) = gameui() else { return };
        let Some(st) = ui.phone_screen_state() else { return };
        let mut line = format!("home={} kind={}", st.home_active, st.focused_app_kind);
        if st.home_active != 0 {
            line.push_str(&format!(
                " focused=0x{:08X} tile=0x{:08X} slot={} fill={} clear={} change={}",
                st.focused_app_id,
                st.focused_tile_id,
                st.focused_slot,
                st.home_fill_generation,
                st.home_clear_generation,
                st.home_change_generation
            ));
            match ui.phone_selected_app() {
                Some(app) => {
                    let name = unsafe { std::ffi::CStr::from_ptr(app.display_name.as_ptr()) }
                        .to_string_lossy();
                    line.push_str(&format!(
                        " selected=0x{:08X} label=0x{:08X} name={:?}",
                        app.id, app.label_hash, name
                    ));
                }
                None => line.push_str(" selected=none"),
            }
            if let Some(grid) = ui.phone_grid_snapshot() {
                let count = (grid.count as usize).min(grid.tiles.len());
                line.push_str(&format!(" grid={} at={}", grid.count, grid.focused_index));
                for (name, id) in crate::bridge::vise::host::tile_ids() {
                    let at = grid.tiles[..count].iter().position(|t| t.app_id == id);
                    let at = match at {
                        Some(slot) => slot.to_string(),
                        None => "missing".to_string(),
                    };
                    line.push_str(&format!(" {name}@{at}"));
                }
            }
            if let Some(b) = ui.sprite_budget() {
                line.push_str(&format!(" sprites={}/{}", b.current, b.cap));
            }
        }
        if line != self.last {
            self.last = line.clone();
            host.log(VISE_LOG_INFO, &format!("phone debug: {line}"));
        }
    }
}
