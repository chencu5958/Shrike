//! Drawing the uploaded picture(s) on the phone's render target: game script
//! sprites (`DRAW_SCRIPT_SPRITE_WITH_UV`) into the phone entity's target.

use super::*;
use super::tiles::{tile_name, tile_rect};

impl PhoneDisplay {
    /// Draw what was last uploaded: all tiles in tile mode, one picture
    /// otherwise.
    pub(super) fn draw_current(&mut self, host: &ViseHost, now: f64, ops: usize) -> Option<GlassStats> {
        if self.tile_mode && self.tile_keys.iter().all(|k| k.is_some()) {
            if !self.ensure(host, now) {
                return None;
            }
            let keys: [u64; TILE_COUNT] = std::array::from_fn(|i| self.tile_keys[i].unwrap_or(0));
            return Some(draw_tiles(host, self.rt, &keys));
        }
        let key = self.picture_key?;
        if self.told_ops != ops {
            self.told_ops = ops;
            host.log(
                VISE_LOG_INFO,
                &format!(
                    "phone display: screen picture {GLASS_W}x{GLASS_H}: {ops} draw op(s) as one sprite (sprite budget {SPRITE_BUDGET})"
                ),
            );
        }
        if self.ensure(host, now) {
            Some(draw_picture(host, self.rt, key))
        } else {
            None
        }
    }
}

/// Draw the uploaded screen picture full screen into the target: one sprite.
pub(super) fn draw_picture(host: &ViseHost, rt: i32, key: u64) -> GlassStats {
    draw_sprites(host, rt, &[(key, GLASS_PICTURE.to_string(), 0, 0, GLASS_W, GLASS_H)])
}

/// Draw all tiles into the target (tile mode): one sprite per tile, from the
/// same frame's uploads.
pub(super) fn draw_tiles(host: &ViseHost, rt: i32, keys: &[u64; TILE_COUNT]) -> GlassStats {
    let sprites: Vec<(u64, String, u32, u32, u32, u32)> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let (x, y, w, h) = tile_rect(i);
            (*key, tile_name(i), x, y, w, h)
        })
        .collect();
    draw_sprites(host, rt, &sprites)
}

/// Draw `(key, name, x, y, w, h)` pictures into render target `rt` and restore
/// the default target.
pub(super) fn draw_sprites(host: &ViseHost, rt: i32, sprites: &[(u64, String, u32, u32, u32, u32)]) -> GlassStats {
    let _ = native::call(
        host,
        native::SET_SCRIPT_GFX_DRAW_ORDER,
        NativeCall::new().i32(DRAW_ORDER),
    );
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(rt));
    let mut drawn = 0u32;
    for (key, name, x, y, w, h) in sprites {
        let cx = (*x as f32 + *w as f32 * 0.5) / GLASS_W as f32;
        let cy = (*y as f32 + *h as f32 * 0.5) / GLASS_H as f32;
        let sw = *w as f32 / GLASS_W as f32;
        let sh = *h as f32 / GLASS_H as f32;
        let call = NativeCall::new()
            .u64(*key)
            .i32(joaat(name) as i32)
            .f32(cx)
            .f32(cy)
            .f32(sw)
            .f32(sh)
            .f32(0.0)
            .i32(255)
            .i32(255)
            .i32(255)
            .i32(255)
            .f32(0.0)
            .f32(0.0)
            .f32(1.0)
            .f32(1.0);
        if native::call(host, native::DRAW_SCRIPT_SPRITE_WITH_UV, call).is_some() {
            drawn += 1;
        }
    }
    let _ = native::call(host, native::SET_TEXT_RENDER_ID, NativeCall::new().i32(0));
    GlassStats {
        sprites: drawn,
        dropped: 0,
    }
}

/// The entity in the player's hands whose model is the ped's phone model.
pub(super) fn find_phone(host: &ViseHost) -> Option<Handle> {
    let ped = native::call(host, native::PLAYER_PED_ID, NativeCall::new())?.handle();
    if ped.is_null() {
        return None;
    }
    let model = native::call(
        host,
        native::GET_MOBILE_PHONE_MODEL_FOR_PED,
        NativeCall::new().handle(ped),
    )?
    .u64();
    if model == 0 {
        return None;
    }
    for hash in [
        native::GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND,
        native::GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND,
    ] {
        let Some(e) = native::call(host, hash, NativeCall::new().handle(ped)).map(|r| r.handle())
        else {
            continue;
        };
        if e.is_null() {
            continue;
        }
        if let Some(m) = native::call(host, native::GET_ENTITY_MODEL, NativeCall::new().handle(e))
        {
            if m.u64() == model {
                return Some(e);
            }
        }
    }
    None
}
