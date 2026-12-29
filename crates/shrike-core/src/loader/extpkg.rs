//! Extension packages: every extension lives in its own folder under
//! `extensions/` and describes itself with a `shrike.ext.json` manifest
//! (schema `shrike.ext.v1`). Loose files in `extensions/` are ignored.
//!
//! ```json
//! {
//!   "schema": "shrike.ext.v1",
//!   "id": "phone",
//!   "name": "Shrike Phone",
//!   "version": "0.1.0",
//!   "entry": "phone.js",
//!   "author": "chencu5958",
//!   "description": "Shrike phone app",
//!   "api": 1
//! }
//! ```

use crate::json::{self, Json};

/// Manifest file name inside an extension folder.
pub const MANIFEST: &str = "shrike.ext.json";
/// The only manifest schema this Core understands.
pub const SCHEMA: &str = "shrike.ext.v1";
/// Extension API version implemented by this Core (`"api"` in the manifest).
pub const API_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionManifest {
    /// Unique extension id; must equal the folder name.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Built bundle path, relative to the extension folder.
    pub entry: String,
    pub author: String,
    pub description: String,
    /// Extension API the bundle was written against.
    pub api: u32,
    /// `"background": [...]`: what may keep running while the game's pause
    /// menu is open ("audio", "video", "tick", "net"). Empty: everything
    /// stops for as long as the menu is up.
    pub background: Vec<String>,
    /// `"bus": {"namespace": "music", "publish": [...], "subscribe": [...]}`:
    /// the app bus keys it may write (publish/emit) and the patterns it may
    /// read / receive events for (`music.nowPlaying` or `music.*`).
    pub bus_publish: Vec<String>,
    pub bus_subscribe: Vec<String>,
    /// `bus.expose`: extra patterns the outside world (the host side) may read.
    pub bus_expose: Vec<String>,
    /// `"net": { "allow": ["host", "*.suffix"] }`: the hosts the extension may
    /// reach with `shrike.http.fetch`. Empty: no network at all.
    pub net_allow: Vec<String>,
    /// `"storage": { "secure": true }`: may use the sealed `shrike.storage.secure`
    /// namespace (Windows DPAPI). The plain namespace needs no grant.
    pub secure_storage: bool,
}

/// Parse and validate a manifest. `folder` is the extension folder name, which
/// the manifest's `id` must match.
pub fn parse_manifest(folder: &str, text: &str) -> Result<ExtensionManifest, String> {
    let root = json::parse(text).map_err(|e| format!("{MANIFEST}: {e}"))?;

    let schema = required_str(&root, "schema")?;
    if schema != SCHEMA {
        return Err(format!(
            "unsupported schema \"{schema}\" (expected \"{SCHEMA}\")"
        ));
    }

    let id = required_str(&root, "id")?;
    if !valid_id(&id) {
        return Err(format!(
            "invalid id \"{id}\" (lowercase letters, digits, '_' or '-')"
        ));
    }
    if id != folder {
        return Err(format!(
            "id \"{id}\" must match the folder name \"{folder}\""
        ));
    }

    let version = required_str(&root, "version")?;
    if !valid_version(&version) {
        return Err(format!("invalid version \"{version}\" (expected x.y.z)"));
    }

    let entry = required_str(&root, "entry")?;
    if !valid_entry(&entry) {
        return Err(format!(
            "invalid entry \"{entry}\" (a relative .js path inside the folder)"
        ));
    }

    let api = match root.get("api") {
        None | Some(Json::Null) => API_VERSION,
        Some(v) => v
            .as_f64()
            .filter(|n| *n >= 0.0 && n.fract() == 0.0)
            .map(|n| n as u32)
            .ok_or_else(|| "\"api\" must be a non-negative integer".to_string())?,
    };
    if api > API_VERSION {
        return Err(format!(
            "needs extension API {api}, Core speaks {API_VERSION}"
        ));
    }

    let background = optional_str_list(&root, "background", &["audio", "video", "tick", "net"])?;
    let (bus_publish, bus_subscribe, bus_expose) = parse_bus(&id, root.get("bus"))?;
    let net_allow = parse_net(root.get("net"))?;
    let secure_storage = parse_storage(root.get("storage"))?;

    Ok(ExtensionManifest {
        id,
        name: optional_str(&root, "name"),
        version,
        entry,
        author: optional_str(&root, "author"),
        description: optional_str(&root, "description"),
        api,
        background,
        bus_publish,
        bus_subscribe,
        bus_expose: bus_expose,
        net_allow,
        secure_storage,
    })
}

/// `"storage"`: `{ "secure": true }` grants the sealed namespace.
fn parse_storage(storage: Option<&Json>) -> Result<bool, String> {
    let Some(storage) = storage else {
        return Ok(false);
    };
    if !matches!(storage, Json::Object(_)) {
        return Err("\"storage\" must be an object like {\"secure\": true}".to_string());
    }
    match storage.get("secure") {
        None | Some(Json::Null) => Ok(false),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err("\"storage.secure\" must be true or false".to_string()),
    }
}

/// `"net"`: the hosts the extension may reach (`"allow": ["music.163.com",
/// "*.example.com"]`). Host names only: no scheme, port, path or space; a
/// wildcard is only a leading `*.`.
fn parse_net(net: Option<&Json>) -> Result<Vec<String>, String> {
    let Some(net) = net else {
        return Ok(Vec::new());
    };
    if !matches!(net, Json::Object(_)) {
        return Err("\"net\" must be an object like {\"allow\": [\"host\"]}".to_string());
    }
    let allow = optional_str_list(net, "allow", &[])?;
    for host in &allow {
        let bad = host.contains('/')
            || host.contains(':')
            || host.contains(' ')
            || host.contains('@')
            || (host.contains('*') && !host.starts_with("*."))
            || host.trim_start_matches("*.").is_empty();
        if bad {
            return Err(format!(
                "\"net.allow\" entry \"{host}\" must be a host name (\"example.com\" or \"*.example.com\")"
            ));
        }
    }
    Ok(allow)
}

/// `"bus"`: the keys the extension may publish and subscribe to. Every
/// publish key must sit under the namespace (`"namespace"` in the manifest,
/// default: the extension id), so no extension can write into another's keys.
fn parse_bus(id: &str, bus: Option<&Json>) -> Result<(Vec<String>, Vec<String>, Vec<String>), String> {
    let Some(bus) = bus else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    if !matches!(bus, Json::Object(_)) {
        return Err("\"bus\" must be an object".to_string());
    }
    let namespace = match bus.get("namespace") {
        None | Some(Json::Null) => id.to_string(),
        Some(v) => match v.as_str() {
            Some(n) if valid_key(n) && !n.contains('.') => n.to_string(),
            _ => return Err("\"bus.namespace\" must be one word (letters, digits, '_' or '-')".to_string()),
        },
    };
    let publish = optional_str_list(bus, "publish", &[])?;
    for key in &publish {
        if !valid_key(key) {
            return Err(format!("\"bus.publish\" key \"{key}\" is not a bus key"));
        }
        if !key.starts_with(&format!("{namespace}.")) {
            return Err(format!(
                "\"bus.publish\" key \"{key}\" must start with \"{namespace}.\" (its namespace)"
            ));
        }
    }
    let subscribe = optional_str_list(bus, "subscribe", &[])?;
    for pattern in &subscribe {
        let base = pattern.strip_suffix(".*").unwrap_or(pattern);
        if !valid_key(base) {
            return Err(format!(
                "\"bus.subscribe\" pattern \"{pattern}\" is not a bus key or \"prefix.*\""
            ));
        }
    }
    let expose = optional_str_list(bus, "expose", &[])?;
    for pattern in &expose {
        let base = pattern.strip_suffix(".*").unwrap_or(pattern);
        if !valid_key(base) {
            return Err(format!(
                "\"bus.expose\" pattern \"{pattern}\" is not a bus key or \"prefix.*\""
            ));
        }
    }
    Ok((publish, subscribe, expose))
}

/// An optional array of strings; every entry must be one of `allowed`
/// (empty `allowed`: any non-empty word).
fn optional_str_list(root: &Json, key: &str, allowed: &[&str]) -> Result<Vec<String>, String> {
    let Some(v) = root.get(key) else {
        return Ok(Vec::new());
    };
    let Json::Array(items) = v else {
        return Err(format!("\"{key}\" must be an array of strings"));
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(format!("\"{key}\" must be an array of strings"));
        };
        if !allowed.is_empty() && !allowed.contains(&text) {
            return Err(format!(
                "\"{key}\": \"{text}\" is not one of {}",
                allowed.join(", ")
            ));
        }
        if text.is_empty() {
            return Err(format!("\"{key}\": entries must not be empty"));
        }
        if !out.iter().any(|t| t == text) {
            out.push(text.to_string());
        }
    }
    Ok(out)
}

/// A bus key: letters, digits, `_`, `-` and `.` (not at either end).
fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

fn required_str(root: &Json, key: &str) -> Result<String, String> {
    match root.get(key) {
        Some(Json::Str(s)) if !s.is_empty() => Ok(s.clone()),
        Some(Json::Str(_)) => Err(format!("\"{key}\" must not be empty")),
        Some(_) => Err(format!("\"{key}\" must be a string")),
        None => Err(format!("missing \"{key}\"")),
    }
}

fn optional_str(root: &Json, key: &str) -> String {
    root.get(key).and_then(Json::as_str).unwrap_or("").to_string()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// `x.y.z`, optionally followed by a `-pre.release` suffix.
fn valid_version(version: &str) -> bool {
    let core = version.split('-').next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A relative `.js` path that stays inside the extension folder.
fn valid_entry(entry: &str) -> bool {
    entry.ends_with(".js")
        && !entry.starts_with('/')
        && !entry.contains('\\')
        && !entry.contains(':')
        && !entry.split('/').any(|part| part.is_empty() || part == "." || part == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{
        "schema": "shrike.ext.v1",
        "id": "phone",
        "name": "Shrike Phone",
        "version": "0.1.0",
        "entry": "phone.js",
        "author": "chencu5958",
        "description": "phone app",
        "api": 1
    }"#;

    #[test]
    fn parses_a_valid_manifest() {
        let m = parse_manifest("phone", GOOD).unwrap();
        assert_eq!(m.id, "phone");
        assert_eq!(m.name, "Shrike Phone");
        assert_eq!(m.version, "0.1.0");
        assert_eq!(m.entry, "phone.js");
        assert_eq!(m.author, "chencu5958");
        assert_eq!(m.api, 1);
    }

    #[test]
    fn optional_fields_default() {
        let m = parse_manifest(
            "probe",
            r#"{"schema": "shrike.ext.v1", "id": "probe", "version": "1.2.3-beta", "entry": "dist/probe.js"}"#,
        )
        .unwrap();
        assert_eq!(m.name, "");
        assert_eq!(m.author, "");
        assert_eq!(m.api, API_VERSION);
        assert_eq!(m.entry, "dist/probe.js");
    }

    #[test]
    fn rejects_wrong_schema_id_version_entry_or_api() {
        let cases: [(&str, &str, &str); 8] = [
            ("phone", r#"{"schema":"shrike.ext.v2","id":"phone","version":"0.1.0","entry":"p.js"}"#, "unsupported schema"),
            ("phone", r#"{"id":"phone","version":"0.1.0","entry":"p.js"}"#, "missing \"schema\""),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"other","version":"0.1.0","entry":"p.js"}"#, "folder name"),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"Phone","version":"0.1.0","entry":"p.js"}"#, "invalid id"),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"phone","version":"1.0","entry":"p.js"}"#, "invalid version"),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"phone","version":"0.1.0","entry":"p.ts"}"#, "invalid entry"),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"phone","version":"0.1.0","entry":"../p.js"}"#, "invalid entry"),
            ("phone", r#"{"schema":"shrike.ext.v1","id":"phone","version":"0.1.0","entry":"p.js","api":2}"#, "needs extension API 2"),
        ];
        for (folder, text, needle) in cases {
            let err = parse_manifest(folder, text).unwrap_err();
            assert!(err.contains(needle), "{err:?} should contain {needle:?}");
        }
    }

    #[test]
    fn rejects_non_json_and_bad_types() {
        assert!(parse_manifest("phone", "not json").is_err());
        assert!(parse_manifest("phone", r#"{"schema": 1}"#).is_err());
        assert!(parse_manifest("phone", r#"{"schema":"shrike.ext.v1","id":"phone","version":"0.1.0","entry":"p.js","api":"1"}"#).is_err());
    }

    #[test]
    fn parses_background_capabilities_and_bus_declarations() {
        let m = parse_manifest(
            "phone-music",
            r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js",
                "background": ["audio", "net"],
                "bus": {"namespace": "music", "publish": ["music.nowPlaying", "music.play"], "subscribe": ["music.*", "clock.time"], "expose": ["music.nowPlaying"]}}"#,
        )
        .unwrap();
        assert_eq!(m.background, vec!["audio".to_string(), "net".to_string()]);
        assert_eq!(m.bus_publish, vec!["music.nowPlaying".to_string(), "music.play".to_string()]);
        assert_eq!(m.bus_subscribe, vec!["music.*".to_string(), "clock.time".to_string()]);
        assert_eq!(m.bus_expose, vec!["music.nowPlaying".to_string()]);

        // Defaults: nothing runs while paused, no bus keys.
        let m = parse_manifest("phone", GOOD).unwrap();
        assert!(m.background.is_empty());
        assert!(m.bus_publish.is_empty());
        assert!(m.bus_subscribe.is_empty());

        // Unknown capability, non-array, key outside the namespace, bad pattern.
        let bad = |text: &str| parse_manifest("phone-music", text).unwrap_err();
        assert!(bad(r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","background":["gpu"]}"#).contains("not one of"));
        assert!(bad(r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","background":"audio"}"#).contains("array"));
        assert!(bad(r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","bus":{"namespace":"music","publish":["other.key"]}}"#).contains("namespace"));
        assert!(bad(r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","bus":{"namespace":"music","publish":["music.a b"]}}"#).contains("not a bus key"));
        assert!(bad(r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","bus":{"namespace":"music","subscribe":["music.*.x"]}}"#).contains("subscribe"));
        // Without a namespace, publish keys sit under the extension id.
        let m = parse_manifest("phone-music", r#"{"schema":"shrike.ext.v1","id":"phone-music","version":"0.1.0","entry":"m.js","bus":{"publish":["phone-music.nowPlaying"]}}"#).unwrap();
        assert_eq!(m.bus_publish, vec!["phone-music.nowPlaying".to_string()]);
    }

    #[test]
    fn storage_secure_is_opt_in() {
        let base = r#"{"schema":"shrike.ext.v1","id":"phone","version":"0.1.0","entry":"p.js""#;
        let with = |extra: &str| parse_manifest("phone", &format!("{base}{extra}}}"));
        assert!(!with("").unwrap().secure_storage, "plain needs no grant");
        assert!(with(r#","storage":{"secure":true}"#).unwrap().secure_storage);
        assert!(!with(r#","storage":{"secure":false}"#).unwrap().secure_storage);
        assert!(with(r#","storage":true"#).unwrap_err().contains("object"));
        assert!(with(r#","storage":{"secure":"yes"}"#).unwrap_err().contains("true or false"));
    }
}
