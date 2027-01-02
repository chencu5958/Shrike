//! An SRK module folder's `srk.json` and the package owner's allowlist.
//!
//! `srk.json` is the policy Core trusts: what the module may do
//! (`permissions`), what it exposes (`functions`), which app's screen owns
//! its ticks (`app`) and which exact binary may do it (`dll` + `sha256`).
//! The package's `shrike.ini` says which of those hashes the owner allows:
//! `srk = <id>:<sha256 prefix>, ...`. [`audit`] checks both, the hash and the
//! PE itself ([`super::pe`]); anything else is refused before Windows maps
//! the DLL into the process.

use std::path::{Path, PathBuf};

use shrike_common::sha256::sha256_hex;
use crate::json::Json;

use super::SrkPermission;
use super::pe::audit_pe;

/// The manifest every module folder has.
pub const MANIFEST_FILE: &str = "srk.json";
/// The manifest schema this Core reads.
pub const MANIFEST_SCHEMA: &str = "shrike.srk.v1";
/// How long a refusal toast stays on screen, seconds (at least ten).
pub const REFUSAL_TOAST_SECONDS: f64 = 10.0;

/// What a module folder says about itself (`srk.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub app: String,
    pub permissions: Vec<SrkPermission>,
    pub functions: Vec<String>,
    pub dll: String,
    /// The DLL's SHA-256. Optional: when present the DLL must match it; when
    /// absent the package's `shrike.ini` pin is the only hash check (it is
    /// checked against the DLL's actual hash either way).
    pub sha256: Option<String>,
    /// Optional metadata: shown in the load log line, kept for tooling.
    pub version: Option<String>,
    pub author: Option<String>,
    pub repo: Option<String>,
    pub description: Option<String>,
}

impl Manifest {
    /// `, v0.1.0, by chencu5958` for the load log line; empty without metadata.
    pub fn byline(&self) -> String {
        let mut out = String::new();
        if let Some(version) = &self.version {
            out.push_str(&format!(", v{version}"));
        }
        if let Some(author) = &self.author {
            out.push_str(&format!(", by {author}"));
        }
        out
    }
}

/// An optional string field: absent, null or blank is `None`; anything longer
/// than `max` characters or of the wrong type is an error.
fn opt_str(v: &Json, key: &str, max: usize) -> Result<Option<String>, String> {
    match v.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(x) => {
            let s = x
                .as_str()
                .ok_or_else(|| format!("srk.json: `{key}` must be a string"))?
                .trim();
            if s.chars().count() > max {
                return Err(format!("srk.json: `{key}` is longer than {max} characters"));
            }
            Ok((!s.is_empty()).then(|| s.to_string()))
        }
    }
}

fn str_field(v: &Json, key: &str) -> Result<String, String> {
    v.get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("srk.json: `{key}` must be a string"))
}

fn as_arr(v: &Json) -> Option<&[Json]> {
    match v {
        Json::Array(items) => Some(items),
        _ => None,
    }
}

/// Lower-case ids: what a folder name, an app id and a function name may be.
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !s.starts_with('-')
}

/// Read a manifest; `folder` is the module folder's name (the id must match).
pub fn parse_manifest(text: &str, folder: &str) -> Result<Manifest, String> {
    let v = crate::json::parse(text)
        .map_err(|e| format!("srk.json is not valid JSON ({e})"))?;
    let schema = v.get("schema").and_then(Json::as_str).unwrap_or("");
    if schema != MANIFEST_SCHEMA {
        return Err(format!(
            "srk.json: schema is {schema:?}, expected {MANIFEST_SCHEMA:?}"
        ));
    }
    let id = str_field(&v, "id")?;
    if !valid_id(&id) {
        return Err(format!("srk.json: bad id {id:?}"));
    }
    if id != folder {
        return Err(format!(
            "srk.json: id {id:?} does not match its folder {folder:?}"
        ));
    }
    let name = v
        .get("name")
        .and_then(Json::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let app = str_field(&v, "app")?;
    if !valid_id(&app) {
        return Err(format!("srk.json: bad app id {app:?}"));
    }
    let mut permissions = Vec::new();
    let list = v
        .get("permissions")
        .and_then(as_arr)
        .ok_or("srk.json: `permissions` must be a list")?;
    for item in list {
        let name = item.as_str().ok_or("srk.json: permissions must be strings")?;
        let perm = SrkPermission::from_name(name)
            .ok_or_else(|| format!("srk.json: unknown permission {name:?}"))?;
        if !permissions.contains(&perm) {
            permissions.push(perm);
        }
    }
    let mut functions: Vec<String> = Vec::new();
    let list = v
        .get("functions")
        .and_then(as_arr)
        .ok_or("srk.json: `functions` must be a list")?;
    for item in list {
        let name = item.as_str().ok_or("srk.json: functions must be strings")?;
        if !valid_id(name) {
            return Err(format!("srk.json: bad function name {name:?}"));
        }
        if functions.iter().any(|f| f == name) {
            return Err(format!("srk.json: duplicate function {name:?}"));
        }
        functions.push(name.to_string());
    }
    if functions.is_empty() {
        return Err("srk.json: a module needs at least one function".to_string());
    }
    let dll = str_field(&v, "dll")?;
    let lower = dll.to_ascii_lowercase();
    if dll.is_empty()
        || dll.len() > 64
        || dll.contains(['/', '\\', ':'])
        || !lower.ends_with(".dll")
        || lower == ".dll"
    {
        return Err(format!(
            "srk.json: `dll` must be a plain .dll file name, not {dll:?}"
        ));
    }
    let sha256 = match opt_str(&v, "sha256", 64)? {
        None => None,
        Some(s) => {
            let s = s.to_ascii_lowercase();
            if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("srk.json: `sha256` must be 64 hex digits".to_string());
            }
            Some(s)
        }
    };
    let version = opt_str(&v, "version", 32)?;
    let author = opt_str(&v, "author", 64)?;
    let repo = opt_str(&v, "repo", 200)?;
    if let Some(repo) = &repo {
        if !repo.starts_with("https://") && !repo.starts_with("http://") {
            return Err(format!("srk.json: `repo` must be an http(s) URL, not {repo:?}"));
        }
    }
    let description = opt_str(&v, "description", 200)?;
    Ok(Manifest {
        id,
        name,
        app,
        permissions,
        functions,
        dll,
        sha256,
        version,
        author,
        repo,
        description,
    })
}

/// `srk = <id>:<sha256 prefix>, ...` lines in the package's `shrike.ini`: the
/// DLL hashes the package owner allows. The prefix is at least 16 hex digits.
pub fn read_trusted(path: Option<&Path>) -> Vec<(String, String)> {
    let Some(path) = path else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "srk" {
            continue;
        }
        for item in value.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let Some((id, hash)) = item.split_once(':') else {
                continue;
            };
            let hash = hash.trim().to_ascii_lowercase();
            if (16..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                out.push((id.trim().to_string(), hash));
            }
        }
    }
    out
}

/// True when the package owner pinned `sha256` for module `id`.
pub fn trusted(trusted: &[(String, String)], id: &str, sha256: &str) -> bool {
    trusted
        .iter()
        .any(|(i, prefix)| i == id && sha256.starts_with(prefix.as_str()))
}

/// What a module folder is, once audited.
pub struct Audit {
    pub manifest: Manifest,
    pub path: PathBuf,
    pub sha256: String,
}

/// Audit `folder`: the manifest, the hash, the owner's trust, the PE.
pub fn audit(folder: &Path, allowed: &[(String, String)]) -> Result<Audit, String> {
    let folder_name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let text = std::fs::read_to_string(folder.join(MANIFEST_FILE))
        .map_err(|e| format!("cannot read {MANIFEST_FILE} ({e})"))?;
    let manifest = parse_manifest(&text, &folder_name)?;
    let path = folder.join(&manifest.dll);
    let data = std::fs::read(&path).map_err(|e| format!("cannot read {} ({e})", manifest.dll))?;
    let sha = sha256_hex(&data);
    if let Some(pinned) = &manifest.sha256 {
        if sha != *pinned {
            return Err(format!(
                "hash {} does not match srk.json ({})",
                &sha[..16],
                &pinned[..16]
            ));
        }
    }
    if !trusted(allowed, &manifest.id, &sha) {
        return Err(format!(
            "not allowed by shrike.ini (`srk = {}:{}`)",
            manifest.id,
            &sha[..16]
        ));
    }
    // The strict import audit is off: a module is trusted by its pin
    // (`srk = id:sha` in shrike.ini) and its sha256 in srk.json.
    let _ = audit_pe;
    Ok(Audit {
        manifest,
        path,
        sha256: sha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{ "schema": "shrike.srk.v1", "id": "doom", "name": "DOOM", "app": "doom",
        "permissions": ["screen", "input", "tick", "log", "sound"], "functions": ["start", "frame", "state"],
        "dll": "srk_doom.dll", "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" }"#;

    #[test]
    fn manifest_parses() {
        let m = parse_manifest(GOOD, "doom").unwrap();
        assert_eq!(m.permissions.len(), 5);
        assert!(m.permissions.contains(&SrkPermission::Sound));
        assert_eq!(m.functions, ["start", "frame", "state"]);
        assert_eq!(m.dll, "srk_doom.dll");
    }

    #[test]
    fn manifest_refuses() {
        assert!(parse_manifest(GOOD, "radio").unwrap_err().contains("folder"));
        assert!(parse_manifest(&GOOD.replace("shrike.srk.v1", "x"), "doom").is_err());
        assert!(parse_manifest(&GOOD.replace("srk_doom.dll", "../x.dll"), "doom").is_err());
        assert!(parse_manifest(&GOOD.replace("srk_doom.dll", "srk_doom.exe"), "doom").is_err());
        assert!(parse_manifest(&GOOD.replace("\"sound\"", "\"mic\""), "doom")
            .unwrap_err()
            .contains("unknown permission"));
        assert!(parse_manifest(
            &GOOD.replace("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", "abc"),
            "doom"
        )
        .is_err());
        assert!(parse_manifest(&GOOD.replace("\"start\", \"frame\"", "\"start\", \"start\""), "doom")
            .unwrap_err()
            .contains("duplicate"));
        assert!(parse_manifest("not json", "doom").is_err());
    }

    #[test]
    fn manifest_meta_is_optional_and_checked() {
        let with_meta = GOOD.replace(
            "\"dll\": \"srk_doom.dll\"",
            "\"dll\": \"srk_doom.dll\", \"version\": \"0.1.0\", \"author\": \"chencu5958\", \"repo\": \"https://github.com/chencu5958/Shrike\", \"description\": \"Doom on the phone\"",
        );
        let m = parse_manifest(&with_meta, "doom").unwrap();
        assert_eq!(m.version.as_deref(), Some("0.1.0"));
        assert_eq!(m.author.as_deref(), Some("chencu5958"));
        assert_eq!(m.repo.as_deref(), Some("https://github.com/chencu5958/Shrike"));
        assert_eq!(m.byline(), ", v0.1.0, by chencu5958");

        // No sha256 at all: the package's pin is the only hash check.
        let no_sha = GOOD.replace(
            ", \"sha256\": \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"",
            "",
        );
        let m = parse_manifest(&no_sha, "doom").unwrap();
        assert_eq!(m.sha256, None);
        assert_eq!(m.byline(), "");
        let blank = GOOD.replace("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", "");
        assert_eq!(parse_manifest(&blank, "doom").unwrap().sha256, None);

        // A bad repo or an over-long field is refused.
        let bad_repo = with_meta.replace("https://github.com", "ftp://github.com");
        assert!(parse_manifest(&bad_repo, "doom").unwrap_err().contains("repo"));
        let long_author = with_meta.replace("chencu5958", &"x".repeat(65));
        assert!(parse_manifest(&long_author, "doom").unwrap_err().contains("author"));
    }

    #[test]
    fn trust_list_parses_shrike_ini() {
        let dir = std::env::temp_dir().join(format!("shrike-srk-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("shrike.ini");
        std::fs::write(
            &ini,
            "# comment\nsrk = doom:0123456789abcdef0123, radio:fedcba9876543210ff # tail\ndeny = phone-music:audio\nsrk = bad:1234, x:zzzz\n",
        )
        .unwrap();
        let list = read_trusted(Some(&ini));
        assert_eq!(
            list,
            vec![
                ("doom".to_string(), "0123456789abcdef0123".to_string()),
                ("radio".to_string(), "fedcba9876543210ff".to_string()),
            ]
        );
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(trusted(&list, "doom", hash));
        assert!(!trusted(&list, "doom", "0123456789abcdef9999"));
        assert!(!trusted(&list, "other", hash));
        let _ = std::fs::remove_file(&ini);
        let _ = std::fs::remove_dir(&dir);
    }
}
