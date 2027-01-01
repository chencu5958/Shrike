//! SRK modules: loading them from the package's `modules/` folder and the
//! per-tick call. The module contract, the audit and the permission checks
//! live in [`crate::srk`].

use std::path::{Path, PathBuf};

use super::*;
use crate::srk::manifest::{self, REFUSAL_TOAST_SECONDS};
use crate::srk::{DllModule, SrkShared};

impl<H: Host> Engine<H> {
    /// Register a module that is already in memory. Tests only: a real
    /// module is a DLL loaded from the package's `modules/` folder by
    /// [`Engine::load_srk_modules`], never compiled into Core.
    #[cfg(test)]
    pub fn register_srk_module(&mut self, module: Box<dyn crate::srk::SrkModule>) -> bool {
        let ok = self.srk.with(|reg| reg.register(module)).unwrap_or(false);
        if !ok {
            self.log("srk: module refused (empty or duplicate id)".into());
        }
        ok
    }

    /// The shared registry (`Engine::srk`): handed to the extension runtime's
    /// bindings so `shrike.srk.*` reaches the same modules.
    pub(crate) fn srk_shared(&self) -> SrkShared {
        self.srk.clone()
    }

    /// Load every SRK module under `dir` — a package's `modules/` folder:
    /// one sub-folder per module, each with its `srk.json` manifest and the
    /// DLL. Core owns this: it audits each folder (manifest, SHA-256, the
    /// owner's allowlist in the package's `shrike.ini`, the PE itself) before
    /// Windows maps anything, and refuses what it does not trust with a log
    /// line and an error toast that stays at least 10 seconds.
    ///
    /// Returns how many modules this call loaded or reloaded; a module that is
    /// already loaded and unchanged is skipped, one whose folder now names
    /// another binary is reloaded in place (a new instance; the old DLL stays
    /// mapped). A bad module is not fatal to the others.
    pub fn load_srk_modules(&mut self, dir: &Path) -> usize {
        let ini = self.ini_path.clone().or_else(|| dir.parent().map(|p| p.join("shrike.ini")));
        let allowed = manifest::read_trusted(ini.as_deref());
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) => {
                self.log(format!("srk: modules dir {} not readable: {err}", dir.display()));
                return 0;
            }
        };
        let mut folders: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        folders.sort();
        let mut loaded = 0;
        for folder in folders {
            let name = folder
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("?")
                .to_string();
            match self.load_srk_module(&folder, &allowed) {
                Ok(true) => loaded += 1,
                Ok(false) => {}
                Err(why) => self.refuse_srk_module(&name, &why),
            }
        }
        loaded
    }

    /// Audit and load one module folder. `Ok(true)`: loaded now. `Ok(false)`:
    /// it was already loaded.
    fn load_srk_module(
        &mut self,
        folder: &Path,
        allowed: &[(String, String)],
    ) -> Result<bool, String> {
        let name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let loaded = self.srk.with(|reg| reg.loaded_sha(&name)).flatten();
        if let Some(sha) = loaded {
            // Already in the process. When the folder now names another
            // binary (a rebuild, packed under a new file name) the new build
            // replaces the old instance; the old DLL stays mapped — it is
            // never unloaded, a frame it presented may still be on screen
            // and a thread of its own may still be running — and only its
            // instance is destroyed. Anything the audit or the load refuses
            // keeps the old instance.
            if !folder.join("srk.json").is_file() {
                return Ok(false);
            }
            let failed = |engine: &mut Self, why: &str| {
                engine.log(format!(
                    "srk: module {name} reload failed: {why} (keeping sha256 {})",
                    &sha[..16]
                ));
            };
            let audit = match manifest::audit(folder, allowed) {
                Ok(audit) => audit,
                Err(why) => {
                    failed(self, &why);
                    return Ok(false);
                }
            };
            if audit.sha256 == sha {
                return Ok(false);
            }
            let module = match DllModule::load(&audit) {
                Ok(module) => module,
                Err(why) => {
                    failed(self, &why);
                    return Ok(false);
                }
            };
            let id = audit.manifest.id.clone();
            let dll = audit.manifest.dll.clone();
            let new_sha = audit.sha256.clone();
            let byline = audit.manifest.byline();
            if !self.srk.with(|reg| reg.replace(Box::new(module))).unwrap_or(false) {
                failed(self, "it is no longer loaded");
                return Ok(false);
            }
            self.log(format!(
                "srk: module {id} reloaded ({dll}, sha256 {}{byline})",
                &new_sha[..16]
            ));
            return Ok(true);
        }
        let audit = manifest::audit(folder, allowed)?;
        let module = DllModule::load(&audit)?;
        let sha = audit.sha256.clone();
        let ok = self.srk.with(|reg| reg.register(Box::new(module))).unwrap_or(false);
        if !ok {
            return Err("its id is already taken".to_string());
        }
        self.log(format!(
            "srk: module {} loaded ({}, sha256 {}{})",
            audit.manifest.id,
            audit.manifest.dll,
            &sha[..16],
            audit.manifest.byline()
        ));
        Ok(true)
    }

    /// Refuse a module folder: log why and raise the toast that stays at
    /// least ten seconds.
    fn refuse_srk_module(&mut self, name: &str, why: &str) {
        self.log(format!("srk: module {name} refused: {why}"));
        self.toast_kind(
            ui::ToastKind::Error,
            &format!("SRK refused: {name} ({why})"),
            REFUSAL_TOAST_SECONDS,
        );
    }

    /// Tick the module whose app screen is up (and only that one, and not
    /// while the game's pause menu is open). Runs before the extension tick,
    /// so the frame a module presents this tick is the one the app draws.
    pub(super) fn srk_tick(&mut self, dt: f64) {
        let active = self.phone.active();
        let mut logs = Vec::new();
        let mut game = crate::api::HostGame(&mut self.host);
        let ticked = self.srk.with(|reg| {
            reg.tick(
                dt,
                active.as_deref(),
                self.paused,
                &self.phone,
                &self.ui,
                self.now,
                Some(&mut game),
                &mut logs,
            );
        });
        if ticked.is_none() {
            // A module call re-entered Core: refuse instead of deadlocking on
            // the registry this thread already holds.
            logs.push("tick skipped: the registry is already in use on this thread".to_string());
        }
        for line in logs {
            self.log(format!("srk: {line}"));
        }
    }
}
