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

    Ok(ExtensionManifest {
        id,
        name: optional_str(&root, "name"),
        version,
        entry,
        author: optional_str(&root, "author"),
        description: optional_str(&root, "description"),
        api,
    })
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
}
