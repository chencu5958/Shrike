//! Module path helpers: where this plugin library was loaded from and where
//! the package's TypeScript extensions live.
//!
//! Two layouts are supported (the first one that exists wins):
//!
//! ```text
//! package layout   <pkg>/plugins/<asi>   -> <pkg>/extensions/*.js
//! flat layout      <plugins>/<asi>       -> <plugins>/extensions/*.js
//! ```

use std::path::PathBuf;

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

/// First existing extensions directory next to the plugin, if any.
pub fn extensions_dir() -> Option<PathBuf> {
    let dir = module_dir()?;
    let candidates = [
        dir.parent().map(|p| p.join("extensions")),
        Some(dir.join("extensions")),
    ];
    candidates.into_iter().flatten().find(|c| c.is_dir())
}
