//! Core's own read-only bus topics: `shrike.menu`, `shrike.phone.focus` and
//! `shrike.language`.

use super::*;

impl<H: Host> Engine<H> {
    /// Publish Core's own read-only state on the app bus (only when it
    /// changed): `shrike.menu` `{open}` (the game's pause menu),
    /// `shrike.phone.focus` `{open, app, textFocus, menu}` and
    /// `shrike.language` `{tag, id}` (the game's language). Extensions read
    /// them with `shrike.bus.get(...)` / `shrike.bus.on(...)` once their
    /// manifest subscribes; the external bridge exposes them read-only.
    pub(super) fn sync_state_topics(&mut self) {
        let menu = self.paused;
        let open = self.phone.is_open();
        let text_focus = self.phone.text_focused();
        let active = self.phone.active();
        let language = &self.language;
        let sig = format!(
            "{menu}|{open}|{text_focus}|{active:?}|{}|{}",
            language.tag, language.id
        );
        if sig == self.state_sig {
            return;
        }
        self.state_sig = sig;
        let app = match &active {
            Some(id) => crate::apps::json_string(id),
            None => "null".to_string(),
        };
        let _ = self.apps.publish_internal(
            "shrike-core",
            "shrike.phone.focus",
            &format!(
                "{{\"open\":{open},\"app\":{app},\"textFocus\":{text_focus},\"menu\":{menu}}}"
            ),
        );
        let _ = self.apps.publish_internal(
            "shrike-core",
            "shrike.menu",
            &format!("{{\"open\":{menu}}}"),
        );
        let tag = crate::apps::json_string(&language.tag);
        let _ = self.apps.publish_internal(
            "shrike-core",
            "shrike.language",
            &format!("{{\"tag\":{tag},\"id\":{}}}", language.id),
        );
    }
}
