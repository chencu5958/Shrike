//! Extension packages: loading `extensions/<id>/shrike.ext.json` and its
//! bundle, hot reload when a file under the folder changes, and `eval` for
//! the dev server.

use super::*;

/// The extensions folder last loaded, with the mtime of every bundle in it.
pub(super) struct ExtDirState {
    dir: std::path::PathBuf,
    stamps: Vec<Stamp>,
    /// `<package>/modules` (the package's SRK modules) and the mtime of every
    /// file in it: a changed module folder is reloaded in place.
    mod_dir: std::path::PathBuf,
    mod_stamps: Vec<Stamp>,
}

/// `ext:item` pairs of one `key = ...` line in the package's `shrike.ini`
/// (`deny = ext:cap, ...`, `net = ext:host, ...`), comma separated.
fn ini_pairs(text: &str, wanted: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != wanted {
            continue;
        }
        for item in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((ext, what)) = item.split_once(':') {
                out.push((ext.trim().to_string(), what.trim().to_string()));
            }
        }
    }
    out
}

fn read_ini_pairs(path: Option<&std::path::Path>, wanted: &str) -> Vec<(String, String)> {
    let Some(path) = path else {
        return Vec::new();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => ini_pairs(&text, wanted),
        Err(_) => Vec::new(),
    }
}

/// Capability denials from the package's `shrike.ini`: lines
/// `deny = ext:cap, ext:cap` (cap: `audio`, `video`, `tick`, `net`). What an
/// extension's manifest declares is what it asks for; a denial here takes it
/// back without touching the extension.
fn read_cap_denies(path: Option<&std::path::Path>) -> Vec<(String, String)> {
    read_ini_pairs(path, "deny")
}

/// Host grants from the package's `shrike.ini`: lines `net = ext:host,
/// ext:*.suffix` (one `ext:host` item per host, like `deny = ext:cap`). The
/// manifest's `net.allow` is what the extension ships with; a grant here adds
/// hosts the package owner allows, for extensions whose sources the user
/// configures (the official music player).
fn read_net_grants(path: Option<&std::path::Path>) -> Vec<(String, String)> {
    read_ini_pairs(path, "net")
}

/// What an extension may reach: the manifest's `net.allow` plus the package
/// owner's `shrike.ini` grants for that extension (`net = ext: host, ...`).
/// Returns the allowlist and how many hosts the grants added.
fn net_allow_for(
    id: &str,
    manifest_allow: &[String],
    grants: &[(String, String)],
) -> (Vec<String>, usize) {
    let mut allow = manifest_allow.to_vec();
    let mut granted = 0;
    for (ext_id, host) in grants {
        if ext_id == id && !host.is_empty() && !allow.contains(host) {
            allow.push(host.clone());
            granted += 1;
        }
    }
    (allow, granted)
}

/// One file of the extensions folder: its path and modification time.
type Stamp = (std::path::PathBuf, std::time::SystemTime);

fn scan_stamps(dir: &std::path::Path) -> Vec<Stamp> {
    fn walk(
        dir: &std::path::Path,
        depth: u8,
        out: &mut Vec<(std::path::PathBuf, std::time::SystemTime)>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, depth + 1, out);
                }
            } else if let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) {
                out.push((path, mtime));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort();
    out
}

/// How often the background watcher rescans the extensions folder.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// The extensions folder watcher. The scan is a recursive `read_dir` plus a
/// `metadata` per file — about 8 ms in game, and on the script thread it was
/// a steady 8–10 ms hitch every half second even with nothing on screen. A
/// background thread does the scanning now and leaves the result in a slot;
/// the tick only takes the slot and reloads when it changed.
pub(super) struct ExtWatch {
    latest: std::sync::Arc<std::sync::Mutex<Option<(Vec<Stamp>, Vec<Stamp>)>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ExtWatch {
    fn start(dir: std::path::PathBuf, modules: std::path::PathBuf) -> Self {
        let latest: std::sync::Arc<std::sync::Mutex<Option<(Vec<Stamp>, Vec<Stamp>)>>> = Default::default();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (slot, flag, folder, mods) = (latest.clone(), stop.clone(), dir, modules);
        let _ = std::thread::Builder::new()
            .name("shrike-ext-watch".into())
            .spawn(move || {
                use std::sync::atomic::Ordering;
                while !flag.load(Ordering::Relaxed) {
                    let stamps = scan_stamps(&folder);
                    let mod_stamps = scan_stamps(&mods);
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((stamps, mod_stamps));
                    // Sleep in short steps so the thread ends promptly.
                    let mut left = WATCH_EVERY;
                    while left > std::time::Duration::ZERO && !flag.load(Ordering::Relaxed) {
                        let step = left.min(std::time::Duration::from_millis(25));
                        std::thread::sleep(step);
                        left = left.saturating_sub(step);
                    }
                }
            });
        Self { latest, stop }
    }

    /// The result of the latest scan, if it has not been taken yet.
    fn take(&self) -> Option<(Vec<Stamp>, Vec<Stamp>)> {
        self.latest.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Drop for ExtWatch {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Severity of a Core log line, for the DebugUI log ring.

impl<H: Host> Engine<H> {
    /// Load a JavaScript extension bundle into the embedded QuickJS runtime.
    /// The runtime is created on first use.
    pub fn load_extension(&mut self, name: &str, source: &str) -> Result<(), ext::ExtError> {
        if self.ext.is_none() {
            self.ext = Some(ext::ExtRuntime::new(
                self.ui.clone(),
                self.phone.clone(),
                self.apps.clone(),
                self.storage.clone(),
                &self.language,
                self.srk_shared(),
            )?);
        }
        if let Some(runtime) = self.ext.as_ref() {
            let result = runtime.load(name, source);
            let error = result.as_ref().err().map(|e| e.to_string());
            self.telemetry.set_extension(name, "", source.len(), error);
            return result;
        }
        Ok(())
    }

    /// The package's `extensions/` folder: extensions resolve their `assets/`
    /// files under it (`shrike.phone.video` / `shrike.phone.audio`).
    pub fn set_extensions_dir(&mut self, dir: &std::path::Path) {
        if !self.data_dir_set {
            if let Some(data) = dir.parent().map(|p| p.join("data")) {
                self.storage = std::sync::Arc::new(crate::storage::Storage::new(data));
            }
        }
        if let Some(ext) = self.ext.as_ref() {
            ext.set_extensions_dir(dir);
        }
    }

    /// Evaluate JavaScript in the extension runtime (the dev server's console).
    pub fn eval(&mut self, code: &str) -> String {
        match self.ext.as_ref() {
            Some(runtime) => runtime.eval(code),
            None => "no extension runtime".to_string(),
        }
    }

    /// Load every `*.js` bundle in `dir` (sorted by file name) into a fresh
    /// QuickJS runtime. Returns the number of extensions that loaded; failures
    /// are logged, not fatal. The folder is remembered: `tick` polls the
    /// bundles' mtimes and reloads when one changes (hot reload).
    /// Load every extension package under `dir` into a fresh QuickJS runtime.
    ///
    /// Layout: `dir/<id>/shrike.ext.json` (schema `shrike.ext.v1`) plus the
    /// built bundle it names. Loose files directly in `dir` are ignored.
    /// Returns the number of extensions that loaded; failures are logged, not
    /// fatal. The folder is remembered: `tick` rescans it and reloads when a
    /// file changed (hot reload).
    pub fn load_extensions_dir(&mut self, dir: &std::path::Path) -> usize {
        // A package's SRK modules live next to its extensions: Core loads
        // them from `<package>/modules/` itself (`Engine::load_srk_modules`).
        let modules = dir
            .parent()
            .map(|package| package.join("modules"))
            .unwrap_or_default();
        if modules.is_dir() {
            self.load_srk_modules(&modules);
        }
        self.ext_failures = 0;
        self.telemetry.clear_extensions();
        self.apps.clear_caps();
        if let Some(ext) = &self.ext {
            ext.clear_net_policies();
            ext.clear_storage_policies();
        }
        let ini = self.ini_path.clone().or_else(|| dir.parent().map(|p| p.join("shrike.ini")));
        let deny = read_cap_denies(ini.as_deref());
        let net_grants = read_net_grants(ini.as_deref());
        match ext::ExtRuntime::new(
            self.ui.clone(),
            self.phone.clone(),
            self.apps.clone(),
            self.storage.clone(),
            &self.language,
            self.srk_shared(),
        ) {
            Ok(runtime) => {
                runtime.set_extensions_dir(dir);
                self.ext = Some(runtime);
            }
            Err(err) => {
                self.log(format!("extensions runtime: {err}"));
                self.ext_failures = 1;
                return 0;
            }
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) => {
                self.log(format!("extensions dir {} not readable: {err}", dir.display()));
                self.ext_failures = 1;
                return 0;
            }
        };
        let mut packages: Vec<std::path::PathBuf> = Vec::new();
        let mut loose = 0usize;
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            if path.is_dir() {
                packages.push(path);
            } else if path
                .extension()
                .is_some_and(|x| x == "js" || x == "ts" || x == "tsx")
            {
                loose += 1;
            }
        }
        packages.sort();
        self.ext_packages.clear();
        let mut loaded = 0;
        let mut failed = 0;
        for folder in packages {
            let folder_name = folder
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let manifest_path = folder.join(extpkg::MANIFEST);
            let Ok(manifest_text) = std::fs::read_to_string(&manifest_path) else {
                self.log(format!(
                    "extensions: {folder_name}/ skipped (no {})",
                    extpkg::MANIFEST
                ));
                continue;
            };
            let mut pkg = dev::DevExt {
                id: folder_name.clone(),
                version: String::new(),
                path: std::path::absolute(&manifest_path).unwrap_or(manifest_path),
                error: None,
            };
            match extpkg::parse_manifest(&folder_name, &manifest_text) {
                Ok(manifest) => {
                    pkg.id = manifest.id.clone();
                    pkg.version = manifest.version.clone();
                    // What it declared is what it gets, minus the `deny` list
                    // of the package's shrike.ini (ext:cap).
                    let mut caps = apps::ExtCaps {
                        bg_audio: manifest.background.iter().any(|c| c == "audio"),
                        bg_video: manifest.background.iter().any(|c| c == "video"),
                        bg_tick: manifest.background.iter().any(|c| c == "tick"),
                        bg_net: manifest.background.iter().any(|c| c == "net"),
                        publish: manifest.bus_publish.clone(),
                        subscribe: manifest.bus_subscribe.clone(),
                        expose: manifest.bus_expose.clone(),
                    };
                    let denied = |cap: &str| deny.iter().any(|(id, c)| id == &manifest.id && c == cap);
                    if denied("audio") {
                        caps.bg_audio = false;
                    }
                    if denied("video") {
                        caps.bg_video = false;
                    }
                    if denied("tick") {
                        caps.bg_tick = false;
                    }
                    if denied("net") {
                        caps.bg_net = false;
                    }
                    self.apps.set_caps(&manifest.id, caps);
                    // What the manifest allows plus what the package owner
                    // granted in shrike.ini (`net = ext: host`).
                    let (allow, granted) =
                        net_allow_for(&manifest.id, &manifest.net_allow, &net_grants);
                    if let Some(ext) = &self.ext {
                        ext.set_net_policy(&manifest.id, allow);
                        ext.set_storage_policy(&manifest.id, manifest.secure_storage);
                    }
                    if granted > 0 {
                        self.log(format!(
                            "extension {}: {granted} net host(s) granted by shrike.ini",
                            manifest.id
                        ));
                    }
                    let entry = folder.join(&manifest.entry);
                    pkg.path = std::path::absolute(&entry).unwrap_or(entry.clone());
                    match std::fs::read_to_string(&entry) {
                        Ok(source) => {
                            let bytes = source.len();
                            match self.load_extension(&manifest.id, &source) {
                                Ok(()) => {
                                    loaded += 1;
                                    self.telemetry.set_extension(
                                        &manifest.id,
                                        &manifest.version,
                                        bytes,
                                        None,
                                    );
                                    self.log(format!(
                                        "extension {} v{} loaded",
                                        manifest.id, manifest.version
                                    ));
                                }
                                Err(err) => {
                                    failed += 1;
                                    self.log(format!("extension {}: {err}", manifest.id));
                                    pkg.error = Some(err.to_string());
                                    self.telemetry.set_extension(
                                        &manifest.id,
                                        &manifest.version,
                                        bytes,
                                        pkg.error.clone(),
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            failed += 1;
                            let message = format!("entry {} not readable: {err}", manifest.entry);
                            self.log(format!("extension {}: {message}", manifest.id));
                            pkg.error = Some(message);
                            self.telemetry.set_extension(
                                &manifest.id,
                                &manifest.version,
                                0,
                                pkg.error.clone(),
                            );
                        }
                    }
                }
                Err(err) => {
                    failed += 1;
                    self.log(format!("extension {folder_name}: {err}"));
                    pkg.error = Some(err.clone());
                    self.telemetry.set_extension(&folder_name, "", 0, Some(err));
                }
            }
            self.ext_packages.push(pkg);
        }
        if loose > 0 {
            self.log(format!(
                "extensions: {loose} loose file(s) in {} ignored - each extension needs its own folder with {}",
                dir.display(),
                extpkg::MANIFEST
            ));
        }
        self.ext_dir = Some(ExtDirState {
            dir: dir.to_path_buf(),
            stamps: scan_stamps(dir),
            mod_dir: modules.clone(),
            mod_stamps: scan_stamps(&modules),
        });
        self.ext_watch = Some(ExtWatch::start(dir.to_path_buf(), modules));
        self.ext_check_at = self.now + 0.5;
        self.ext_failures = failed;
        loaded
    }

    /// Poll the extensions folder; when any file under it changed (or a package
    /// was added / removed), reload everything. The folder itself is scanned
    /// by [`ExtWatch`] on its own thread; this only reads what the watcher
    /// found since the last call, so it costs nothing on the tick thread.
    pub(super) fn poll_extension_changes(&mut self) {
        if self.now < self.ext_check_at {
            return;
        }
        self.ext_check_at = self.now + 0.5;
        let Some(state) = self.ext_dir.as_ref() else {
            return;
        };
        let Some((stamps, mod_stamps)) = self.ext_watch.as_ref().and_then(|w| w.take()) else {
            return;
        };
        if stamps == state.stamps {
            // The bundles did not change; a module folder might have. The
            // reload of a module is in place (new instance, old DLL stays
            // mapped) and skips the modules whose binary is unchanged.
            if mod_stamps != state.mod_stamps {
                let modules = state.mod_dir.clone();
                if let Some(state) = self.ext_dir.as_mut() {
                    state.mod_stamps = mod_stamps;
                }
                self.log("srk: modules changed on disk - reloading".to_string());
                self.load_srk_modules(&modules);
            }
            return;
        }
        let dir = state.dir.clone();
        self.log("extensions changed on disk - reloading".to_string());
        self.telemetry.reloads += 1;
        if let Some(server) = &self.dev {
            server.bump_reload();
        }
        let count = self.load_extensions_dir(&dir);
        self.log(format!("extensions reloaded: {count} bundle(s)"));
        let failed = self.ext_failures;
        if failed > 0 {
            self.toast_kind(
                ui::ToastKind::Warning,
                &format!("Extensions reloaded: {failed} failed"),
                5.0,
            );
        } else {
            self.toast_kind(
                ui::ToastKind::Info,
                &format!("Extensions reloaded ({count})"),
                5.0,
            );
        }
    }

    /// Events extensions sent to the host (`shrike.host.emit`), as (name,
    /// JSON payload).
    pub fn ext_events(&self) -> &[(String, String)] {
        &self.ext_events
    }

    /// Take the event log accumulated so far (used by host adapters that
    /// forward Core's lines to their own log).
    pub fn take_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.events)
    }

    /// Take the extension-emitted events accumulated so far.
    pub fn take_ext_events(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.ext_events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // shrike.ini: `net = ext:host, ext:*.suffix` per granted host (the same
    // ext:item shape as `deny = ext:cap`).
    const INI: &str = "# owner grants\nnet = player:api.example.com, player:*.cdn.example.com # music\nnet = other:x.test\ndeny = player:audio\n";

    #[test]
    fn shrike_ini_net_grants_add_hosts_for_a_user_configured_source() {
        let grants = ini_pairs(INI, "net");
        assert_eq!(
            grants,
            vec![
                ("player".to_string(), "api.example.com".to_string()),
                ("player".to_string(), "*.cdn.example.com".to_string()),
                ("other".to_string(), "x.test".to_string()),
            ]
        );
        // The manifest's own allowlist plus the owner's grants for it; a host
        // already in the manifest is not listed twice.
        let manifest = vec!["manifest.example".to_string(), "api.example.com".to_string()];
        let (allow, granted) = net_allow_for("player", &manifest, &grants);
        assert_eq!(
            allow,
            vec![
                "manifest.example".to_string(),
                "api.example.com".to_string(),
                "*.cdn.example.com".to_string(),
            ]
        );
        assert_eq!(granted, 1);
        // An extension the owner granted nothing to keeps exactly its manifest
        // list (empty: no network at all).
        let (allow, granted) = net_allow_for("unlisted", &manifest, &grants);
        assert_eq!((allow, granted), (manifest.clone(), 0));
        assert_eq!(
            net_allow_for("unlisted", &[], &grants),
            (Vec::new(), 0)
        );
        // The `deny` lines of the same file still parse as before.
        assert_eq!(
            ini_pairs(INI, "deny"),
            vec![("player".to_string(), "audio".to_string())]
        );
    }
}
