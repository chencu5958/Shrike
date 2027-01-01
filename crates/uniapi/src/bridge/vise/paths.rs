//! Module path helpers: where this plugin library was loaded from and where
//! the package's TypeScript extensions live.
//!
//! Two layouts are supported (the first one that exists wins):
//!
//! ```text
//! package layout   <pkg>/plugins/<asi>   -> <pkg>/extensions/*.js
//! flat layout      <plugins>/<asi>       -> <plugins>/extensions/*.js
//! ```
//!
//! A `root = <dir>` line in the package's `shrike.ini` (relative paths resolve
//! against the package folder) moves the data root out of the VISE package:
//! `extensions/`, `modules/` and `textures/media/` live in that folder, while
//! the package keeps only the plugin, `vise.mod.json` and the ini. The package
//! then never grows and never meets VISE's package size caps.
use std::path::{Path, PathBuf};

/// Anchor whose address identifies this module image for
/// `GetModuleHandleExW(FROM_ADDRESS)`.
fn anchor() {}

/// Directory this module was loaded from (`.../plugins`).
#[cfg(windows)]
pub fn module_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut *mut std::ffi::c_void) -> i32;
        fn GetModuleFileNameW(hmod: *mut std::ffi::c_void, buf: *mut u16, len: u32) -> u32;
    }
    const FROM_ADDRESS: u32 = 0x0000_0004;
    const UNCHANGED_REFCOUNT: u32 = 0x0000_0002;

    let mut hmod: *mut std::ffi::c_void = std::ptr::null_mut();
    let ok = unsafe {
        GetModuleHandleExW(
            FROM_ADDRESS | UNCHANGED_REFCOUNT,
            anchor as *const u16,
            &mut hmod,
        )
    };
    if ok == 0 {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    path.parent().map(|p| p.to_path_buf())
}

#[cfg(not(windows))]
pub fn module_dir() -> Option<PathBuf> {
    None
}

/// Where Shrike keeps its data and the `shrike.ini` that goes with it.
pub struct Layout {
    /// Holds `extensions/`, `modules/` and `textures/media/`.
    pub data: PathBuf,
    /// The trust file (`srk =`, `net =`, `deny =`): the package's
    /// `shrike.ini` when `root =` sends the data elsewhere, otherwise the
    /// ini in the data folder.
    pub ini: PathBuf,
}

/// `root = <dir>` from a `shrike.ini`; relative paths resolve against `base`.
fn ini_root(ini: &Path, base: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(ini).ok()?;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        if !key.trim().eq_ignore_ascii_case("root") {
            continue;
        }
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            return None;
        }
        let path = Path::new(value);
        let root = if path.is_absolute() { path.to_path_buf() } else { base.join(path) };
        return root.is_dir().then_some(root);
    }
    None
}

/// The data root and the ini that applies to it.
pub fn layout() -> Option<Layout> {
    let dir = module_dir()?;
    let package = dir.parent()?;
    let package_ini = package.join("shrike.ini");
    if let Some(root) = ini_root(&package_ini, package) {
        return Some(Layout { data: root, ini: package_ini });
    }
    let data = if package.join("extensions").is_dir() {
        package.to_path_buf()
    } else if dir.join("extensions").is_dir() {
        dir.to_path_buf()
    } else {
        package.to_path_buf()
    };
    let ini = data.join("shrike.ini");
    Some(Layout { data, ini })
}

/// The folder holding the extensions: `<data root>/extensions`.
pub fn extensions_dir() -> Option<PathBuf> {
    layout().map(|l| l.data.join("extensions"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("shrike-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_root_line_moves_the_data_root_and_a_bad_one_is_ignored() {
        let base = temp_dir("root");
        let data = base.join("shrike");
        std::fs::create_dir_all(&data).unwrap();
        let ini = base.join("shrike.ini");

        // Relative to the package folder, with a trailing comment.
        std::fs::write(&ini, "# owner\nroot = shrike   # data folder\n").unwrap();
        assert_eq!(ini_root(&ini, &base), Some(data.clone()));

        // Quoted absolute path.
        std::fs::write(&ini, format!("root = \"{}\"\n", data.display())).unwrap();
        assert_eq!(ini_root(&ini, &base), Some(data.clone()));

        // A root that is not a directory falls back to the package folder.
        std::fs::write(&ini, "root = missing\n").unwrap();
        assert_eq!(ini_root(&ini, &base), None);

        // Other keys are not the root.
        std::fs::write(&ini, "net = player:example.com\ndeny = player:audio\n").unwrap();
        assert_eq!(ini_root(&ini, &base), None);

        // No ini at all.
        assert_eq!(ini_root(&base.join("absent.ini"), &base), None);

        let _ = std::fs::remove_dir_all(&base);
    }
}
