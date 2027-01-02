//! Interface-name translation table: VISE C ABI name -> UniAPI interface.
//!
//! This folder holds nothing but this table. The adapter code that actually
//! talks to VISE lives on the UniAPI side (`bridge::vise::hud`, `gameui`,
//! `phone`, `host`); each entry names the VISE slot that code reads and the
//! UniAPI interface it is translated to.
//!
//! The test at the bottom checks every VISE name against the generated ABI
//! (`bridge::vise::abi`), so the table cannot drift from the headers.

/// One translation entry.
pub struct Entry {
    /// Which VISE table the slot belongs to: `host`, `draw`, `gameui` or
    /// `core` (an export of `vise_core.dll`).
    pub table: &'static str,
    /// Field name in the generated C struct (or the `vise_core_*` export).
    pub vise: &'static str,
    /// UniAPI interface the slot is translated to.
    pub uniapi: &'static str,
}

/// Every VISE slot the bridge calls, in ABI order.
pub const TABLE: &[Entry] = &[
    // --- vise_host_api_v1 ---
    Entry { table: "host", vise: "log", uniapi: "ViseHost::log" },
    Entry { table: "host", vise: "register_tick", uniapi: "init_plugin" },
    Entry { table: "host", vise: "query_capability", uniapi: "ViseHost::capability" },
    Entry { table: "host", vise: "subscribe_event", uniapi: "ViseHost::subscribe" },
    Entry { table: "host", vise: "emit_event", uniapi: "ViseHost::emit" },
    Entry { table: "host", vise: "register_hud", uniapi: "ViseHost::register_hud" },
    // --- vise_draw_api_v1 ---
    Entry { table: "draw", vise: "draw_rect", uniapi: "UiFrame::rect" },
    Entry { table: "draw", vise: "draw_rect_outline", uniapi: "UiFrame::rect_outline" },
    Entry { table: "draw", vise: "draw_line", uniapi: "UiFrame::line" },
    Entry { table: "draw", vise: "draw_rect_gradient", uniapi: "UiFrame::gradient_rect" },
    Entry { table: "draw", vise: "draw_text_px", uniapi: "UiFrame::text" },
    Entry { table: "draw", vise: "measure_text_px", uniapi: "UiFrame::text_max" },
    Entry { table: "draw", vise: "push_clip_rect", uniapi: "UiFrame::push_clip" },
    Entry { table: "draw", vise: "pop_clip_rect", uniapi: "UiFrame::pop_clip" },
    Entry { table: "draw", vise: "create_canvas", uniapi: "UiFrame::upload_image" },
    Entry { table: "draw", vise: "update_canvas", uniapi: "UiFrame::upload_image" },
    Entry { table: "draw", vise: "draw_canvas", uniapi: "UiFrame::image" },
    Entry { table: "draw", vise: "destroy_canvas", uniapi: "UiFrame::upload_image" },
    // --- vise_gameui_api_v1 ---
    Entry { table: "gameui", vise: "phone_app_add", uniapi: "GameUi::phone_app_add" },
    Entry { table: "gameui", vise: "phone_app_poll", uniapi: "GameUi::phone_app_poll" },
    Entry { table: "gameui", vise: "picture_rgba", uniapi: "GameUi::picture_rgba" },
    Entry { table: "gameui", vise: "radio_station_add", uniapi: "GameUi::radio_station_add" },
    Entry { table: "gameui", vise: "radio_station_remove", uniapi: "GameUi::radio_station_remove" },
    Entry { table: "gameui", vise: "radio_tile_set", uniapi: "GameUi::radio_tile_set" },
    // --- vise_core.dll exports ---
    Entry { table: "core", vise: "vise_core_get_gameui_api", uniapi: "GameUi::acquire" },
];

/// Entries for one VISE table.
pub fn entries(table: &str) -> impl Iterator<Item = &'static Entry> {
    TABLE.iter().filter(move |e| e.table == table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::vise::abi::{
        VISE_DRAW_API_V1_FIELDS, VISE_GAMEUI_API_V1_FIELDS, VISE_HOST_API_V1_FIELDS,
    };

    #[test]
    fn every_entry_names_a_real_vise_slot() {
        for entry in TABLE {
            let fields: &[&str] = match entry.table {
                "host" => VISE_HOST_API_V1_FIELDS,
                "draw" => VISE_DRAW_API_V1_FIELDS,
                "gameui" => VISE_GAMEUI_API_V1_FIELDS,
                // Core exports are functions, not slots of a table.
                "core" => continue,
                other => panic!("unknown table `{other}`"),
            };
            assert!(
                fields.contains(&entry.vise),
                "`{}` is not a slot of the {} table",
                entry.vise,
                entry.table
            );
        }
    }

    #[test]
    fn table_has_no_duplicate_entries() {
        for (i, a) in TABLE.iter().enumerate() {
            for b in &TABLE[i + 1..] {
                assert!(
                    !(a.table == b.table && a.vise == b.vise),
                    "duplicate entry {}/{}",
                    a.table,
                    a.vise
                );
            }
        }
    }
}
