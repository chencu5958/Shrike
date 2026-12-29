//! Persistent storage for extensions (`shrike.storage`).
//!
//! Two namespaces per extension, both a JSON object of `key -> value`:
//!
//! - **plain** (`<data>/extensions/<id>/plain.json`): readable, editable,
//!   portable. Settings, UI state, cache indexes, anything the player may
//!   back up or edit by hand.
//! - **secure** (`<data>/extensions/<id>/secure.bin`): the same JSON text
//!   sealed with Windows DPAPI (`CryptProtectData`, current-user scope).
//!   Bound to this Windows user on this machine: a copy on another machine or
//!   under another user does not decrypt. Tokens and other credentials go here.
//!
//! Values cross the extension boundary as JSON text (`JSON.stringify` on the
//! JS side). Keys are 1..=128 bytes without NUL. Quotas per extension: plain
//! 256 KiB, secure 64 KiB (the size of the stored JSON text).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Largest plain JSON file of one extension (bytes).
pub const PLAIN_QUOTA: usize = 256 * 1024;
/// Largest secure JSON file of one extension (bytes, before sealing).
pub const SECURE_QUOTA: usize = 64 * 1024;
/// Longest key (bytes).
pub const MAX_KEY: usize = 128;

#[derive(Default)]
struct Inner {
    /// (extension id, secure) -> its key/value map, loaded from disk once.
    /// A namespace whose file cannot be read stays `Unreadable` until the
    /// extension clears it, so its file is never overwritten with an empty map.
    cache: std::collections::HashMap<(String, bool), Loaded>,
}

/// One namespace as it was found on disk.
enum Loaded {
    Ready(BTreeMap<String, String>),
    /// The file is there but cannot be read (sealed for another user or
    /// machine, or not a JSON object). Carries the message for the caller.
    Unreadable(String),
}

pub struct Storage {
    root: PathBuf,
    inner: Mutex<Inner>,
}

impl Default for Storage {
    fn default() -> Self {
        Self::new(PathBuf::from("data"))
    }
}

impl Storage {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// The data folder this storage lives in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// File of one namespace: `<root>/extensions/<id>/plain.json` or `secure.bin`.
    pub fn file(&self, ext: &str, secure: bool) -> PathBuf {
        self.root
            .join("extensions")
            .join(safe_id(ext))
            .join(if secure { "secure.bin" } else { "plain.json" })
    }

    /// Read the value of `key` (JSON text), `None` when it is not set.
    pub fn get(&self, ext: &str, secure: bool, key: &str) -> Result<Option<String>, String> {
        check_key(key)?;
        let mut inner = self.inner.lock().map_err(|_| "storage lock poisoned".to_string())?;
        let map = self.map(&mut inner, ext, secure)?;
        Ok(map.get(key).cloned())
    }

    /// Store `value` (JSON text) under `key`.
    pub fn set(&self, ext: &str, secure: bool, key: &str, value: &str) -> Result<(), String> {
        check_key(key)?;
        if crate::json::parse(value).is_err() {
            return Err("the value is not valid JSON".to_string());
        }
        let mut inner = self.inner.lock().map_err(|_| "storage lock poisoned".to_string())?;
        let map = self.map(&mut inner, ext, secure)?;
        map.insert(key.to_string(), value.to_string());
        if let Err(e) = self.persist(ext, secure, map) {
            // Keep the cache in step with the disk: reload on the next call.
            inner.cache.remove(&(ext.to_string(), secure));
            return Err(e);
        }
        Ok(())
    }

    /// Remove `key`; true when it was there.
    pub fn remove(&self, ext: &str, secure: bool, key: &str) -> Result<bool, String> {
        check_key(key)?;
        let mut inner = self.inner.lock().map_err(|_| "storage lock poisoned".to_string())?;
        let map = self.map(&mut inner, ext, secure)?;
        let had = map.remove(key).is_some();
        if had {
            if let Err(e) = self.persist(ext, secure, map) {
                inner.cache.remove(&(ext.to_string(), secure));
                return Err(e);
            }
        }
        Ok(had)
    }

    /// Every key of the namespace, sorted.
    pub fn keys(&self, ext: &str, secure: bool) -> Result<Vec<String>, String> {
        let mut inner = self.inner.lock().map_err(|_| "storage lock poisoned".to_string())?;
        let map = self.map(&mut inner, ext, secure)?;
        Ok(map.keys().cloned().collect())
    }

    /// Drop the whole namespace (file and cache). This is also how a namespace
    /// whose file could not be read is reset.
    pub fn clear(&self, ext: &str, secure: bool) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(|_| "storage lock poisoned".to_string())?;
        inner.cache.remove(&(ext.to_string(), secure));
        let file = self.file(ext, secure);
        match std::fs::remove_file(&file) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot clear {}: {e}", file.display())),
        }
    }

    /// The map of one namespace, read from disk the first time. A file that is
    /// there but unreadable is an error, not an empty map.
    fn map<'a>(
        &self,
        inner: &'a mut Inner,
        ext: &str,
        secure: bool,
    ) -> Result<&'a mut BTreeMap<String, String>, String> {
        let key = (ext.to_string(), secure);
        if !inner.cache.contains_key(&key) {
            let loaded = self.read(ext, secure);
            inner.cache.insert(key.clone(), loaded);
        }
        match inner.cache.get_mut(&key).expect("just inserted") {
            Loaded::Ready(map) => Ok(map),
            Loaded::Unreadable(why) => Err(why.clone()),
        }
    }

    /// Load one namespace. A missing file is an empty namespace; a file that
    /// is there but unreadable is reported and left untouched.
    fn read(&self, ext: &str, secure: bool) -> Loaded {
        let file = self.file(ext, secure);
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Loaded::Ready(BTreeMap::new());
            }
            Err(e) => {
                return Loaded::Unreadable(format!("cannot read {}: {e}", file.display()));
            }
        };
        let text = if secure {
            match unprotect(&bytes) {
                Ok(plain) => match String::from_utf8(plain) {
                    Ok(text) => text,
                    Err(_) => {
                        return Loaded::Unreadable(format!(
                            "{} does not decrypt to text; the file was left as it is (clear() resets it)",
                            file.display()
                        ));
                    }
                },
                Err(e) => {
                    return Loaded::Unreadable(format!(
                        "{} cannot be decrypted ({e}): it was sealed for another user or machine, or is damaged. The file was left as it is; clear() resets it",
                        file.display()
                    ));
                }
            }
        } else {
            match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    return Loaded::Unreadable(format!(
                        "{} is not UTF-8 text; fix it or clear() it",
                        file.display()
                    ));
                }
            }
        };
        if text.trim().is_empty() {
            return Loaded::Ready(BTreeMap::new());
        }
        match crate::json::parse(&text) {
            Ok(crate::json::Json::Object(fields)) => {
                let mut map = BTreeMap::new();
                for (k, v) in fields {
                    map.insert(k, crate::json::stringify(&v));
                }
                Loaded::Ready(map)
            }
            Ok(_) => Loaded::Unreadable(format!(
                "{} is not a JSON object; fix it or clear() it",
                file.display()
            )),
            Err(e) => Loaded::Unreadable(format!(
                "{} is not valid JSON ({e}); fix it or clear() it",
                file.display()
            )),
        }
    }

    /// Write the namespace back: plain JSON text, sealed when secure, through a
    /// temporary file so a crash never leaves half a file.
    fn persist(&self, ext: &str, secure: bool, map: &BTreeMap<String, String>) -> Result<(), String> {
        let text = object_text(map);
        let quota = if secure { SECURE_QUOTA } else { PLAIN_QUOTA };
        if text.len() > quota {
            return Err(format!(
                "storage quota exceeded ({} bytes, limit {quota})",
                text.len()
            ));
        }
        let file = self.file(ext, secure);
        let dir = file.parent().ok_or_else(|| "bad storage path".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let bytes = if secure { protect(text.as_bytes())? } else { text.into_bytes() };
        let tmp = file.with_extension(if secure { "bin.tmp" } else { "json.tmp" });
        std::fs::write(&tmp, &bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot save {}: {e}", file.display())
        })
    }
}

/// `{"key":value,...}` from cached JSON texts (keys escaped, values as stored).
fn object_text(map: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in map.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&crate::json::stringify(&crate::json::Json::Str(k.clone())));
        out.push(':');
        out.push_str(v);
    }
    out.push('}');
    out
}

/// Keys: 1..=128 bytes, no NUL.
fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_KEY || key.as_bytes().contains(&0) {
        return Err(format!(
            "invalid storage key (1..={MAX_KEY} bytes, no NUL): {key:?}"
        ));
    }
    Ok(())
}

/// Folder name of an extension: only `[a-z0-9_-]`, anything else becomes `_`.
fn safe_id(ext: &str) -> String {
    let mut out: String = ext
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if out.is_empty() {
        out.push('_');
    }
    out
}

#[cfg(windows)]
fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::protect(plain)
}

#[cfg(windows)]
fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::unprotect(sealed)
}

#[cfg(not(windows))]
fn protect(_plain: &[u8]) -> Result<Vec<u8>, String> {
    Err("secure storage needs Windows DPAPI".to_string())
}

#[cfg(not(windows))]
fn unprotect(_sealed: &[u8]) -> Result<Vec<u8>, String> {
    Err("secure storage needs Windows DPAPI".to_string())
}

/// Windows DPAPI (`crypt32`): `CryptProtectData` / `CryptUnprotectData` in the
/// current-user scope. No key of our own is kept: the OS derives it from the
/// user's logon credentials, so the file is useless on another machine or user.
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            description: *const u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            description: *mut *mut u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    /// `CRYPTPROTECT_UI_FORBIDDEN`: never show a prompt from a game thread.
    const UI_FORBIDDEN: u32 = 0x1;

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let input = DataBlob {
            cb_data: plain.len() as u32,
            pb_data: plain.as_ptr() as *mut u8,
        };
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "DPAPI could not protect the data ({})",
                std::io::Error::last_os_error()
            ));
        }
        let bytes = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize) }.to_vec();
        unsafe {
            LocalFree(out.pb_data as *mut c_void);
        }
        Ok(bytes)
    }

    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, String> {
        let input = DataBlob {
            cb_data: sealed.len() as u32,
            pb_data: sealed.as_ptr() as *mut u8,
        };
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "DPAPI could not unprotect the data ({})",
                std::io::Error::last_os_error()
            ));
        }
        let bytes = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize) }.to_vec();
        unsafe {
            LocalFree(out.pb_data as *mut c_void);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("shrike-storage-{name}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plain_values_survive_a_new_instance() {
        let root = temp_root("plain");
        let st = Storage::new(root.clone());
        assert_eq!(st.get("phone-music", false, "volume").unwrap(), None);
        st.set("phone-music", false, "volume", "0.5").unwrap();
        st.set("phone-music", false, "last", "\"charts\"").unwrap();
        assert_eq!(st.get("phone-music", false, "volume").unwrap().as_deref(), Some("0.5"));
        // The file is readable JSON text.
        let text = std::fs::read_to_string(st.file("phone-music", false)).unwrap();
        assert_eq!(text, "{\"last\":\"charts\",\"volume\":0.5}");
        assert_eq!(st.keys("phone-music", false).unwrap(), vec!["last".to_string(), "volume".to_string()]);
        // Another instance reads the same file; another extension has its own.
        let again = Storage::new(root.clone());
        assert_eq!(again.get("phone-music", false, "last").unwrap().as_deref(), Some("\"charts\""));
        assert_eq!(again.get("other", false, "volume").unwrap(), None);
        assert!(again.remove("phone-music", false, "volume").unwrap());
        assert!(!again.remove("phone-music", false, "volume").unwrap());
        again.clear("phone-music", false).unwrap();
        assert_eq!(again.keys("phone-music", false).unwrap(), Vec::<String>::new());
        again.set("phone-music", false, "a", "1").unwrap();
        let text = std::fs::read_to_string(again.file("phone-music", false)).unwrap();
        assert_eq!(text, "{\"a\":1}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_keys_values_and_oversize_writes_are_refused() {
        let root = temp_root("refuse");
        let st = Storage::new(root.clone());
        assert!(st.get("e", false, "").is_err());
        assert!(st.set("e", false, &"k".repeat(MAX_KEY + 1), "1").is_err());
        assert!(st.set("e", false, "k", "not json").is_err());
        let big = format!("\"{}\"", "x".repeat(PLAIN_QUOTA));
        let err = st.set("e", false, "big", &big).unwrap_err();
        assert!(err.contains("quota"), "{err}");
        assert_eq!(st.keys("e", false).unwrap(), Vec::<String>::new(), "the failed write is not kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_file_is_reported_and_never_overwritten() {
        let root = temp_root("corrupt");
        let st = Storage::new(root.clone());
        let file = st.file("e", false);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{not json").unwrap();
        let err = st.get("e", false, "k").unwrap_err();
        assert!(err.contains("not valid JSON"), "{err}");
        assert!(st.set("e", false, "k", "true").is_err(), "a write must not replace the file");
        assert!(st.keys("e", false).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{not json", "the file is left as it was");
        // An empty file is just an empty namespace.
        std::fs::write(&file, "").unwrap();
        let fresh = Storage::new(root.clone());
        assert_eq!(fresh.get("e", false, "k").unwrap(), None);
        fresh.set("e", false, "k", "1").unwrap();
        // A JSON value that is not an object is refused too; clear() is the way out.
        std::fs::write(&file, "[1,2]").unwrap();
        let again = Storage::new(root.clone());
        assert!(again.get("e", false, "k").unwrap_err().contains("not a JSON object"));
        again.clear("e", false).unwrap();
        assert_eq!(again.get("e", false, "k").unwrap(), None);
        again.set("e", false, "k", "true").unwrap();
        assert_eq!(again.get("e", false, "k").unwrap().as_deref(), Some("true"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn secure_values_are_sealed_with_dpapi() {
        let root = temp_root("secure");
        let st = Storage::new(root.clone());
        st.set("app", true, "token", "\"secret-token\"").unwrap();
        let bytes = std::fs::read(st.file("app", true)).unwrap();
        assert!(
            !bytes.windows(12).any(|w| w == b"secret-token"),
            "the sealed file must not hold the plaintext"
        );
        let again = Storage::new(root.clone());
        assert_eq!(again.get("app", true, "token").unwrap().as_deref(), Some("\"secret-token\""));
        // A file sealed for another user or machine (here: random bytes) is
        // reported, not read as empty, and a write does not replace it.
        std::fs::write(st.file("app", true), [1u8, 2, 3, 4]).unwrap();
        let broken = Storage::new(root.clone());
        let err = broken.get("app", true, "token").unwrap_err();
        assert!(err.contains("cannot be decrypted"), "{err}");
        assert!(broken.set("app", true, "token", "42").is_err());
        assert_eq!(std::fs::read(broken.file("app", true)).unwrap(), vec![1u8, 2, 3, 4]);
        // clear() resets it and writes work again.
        broken.clear("app", true).unwrap();
        assert_eq!(broken.get("app", true, "token").unwrap(), None);
        broken.set("app", true, "token", "42").unwrap();
        assert_eq!(broken.get("app", true, "token").unwrap().as_deref(), Some("42"));
        // Secure and plain namespaces are separate.
        assert_eq!(st.get("app", false, "token").unwrap(), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
