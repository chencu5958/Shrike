//! A loaded SRK module DLL and the instance Core talks to.
//!
//! [`DllModule::load`] takes an [`Audit`] that passed, loads the DLL with
//! only its own folder and System32 on the search path, asks it what it is
//! (`srk_module_query`, which must match the manifest exactly), gives it the
//! host table ([`super::ffi`]) and creates the instance (`srk_module_create`).
//! The DLL is never unloaded: a module lives as long as Core does, since a
//! frame it presented may still be on screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use srk_abi::*;

use super::ffi::{HostState, game_api, host_api};
use super::manifest::Audit;
use super::{SrkContext, SrkModule, SrkPermission};

fn same_set<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// One loaded module: the DLL, its host table and the instance Core talks to.
pub struct DllModule {
    id: String,
    app: String,
    permissions: Vec<SrkPermission>,
    functions: Vec<String>,
    sha256: String,
    path: PathBuf,
    /// The HMODULE, as an integer (kept only for reference).
    _module: isize,
    api: *mut SrkModuleV1,
    state: Box<HostState>,
    /// The table the DLL was created with; it points at `state`, so it must
    /// outlive the instance.
    _host: Box<SrkHostApiV1>,
    /// The game table the DLL was created with (same `ctx` as `_host`).
    _game: Box<SrkGameApiV1>,
}

// SAFETY: the raw pointers only lead to the loaded DLL and to `state`, and
// both are only touched while the registry mutex is held (one thread at a
// time).
unsafe impl Send for DllModule {}

impl DllModule {
    /// Where the DLL was loaded from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load the audited DLL, ask it what it is and create its instance.
    #[cfg(windows)]
    pub fn load(audit: &Audit) -> Result<DllModule, String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        use windows::core::PCWSTR;

        let wide: Vec<u16> = audit
            .path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // Only the module's own folder and System32: no search-path hijack.
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let hmodule = unsafe { LoadLibraryExW(PCWSTR::from_raw(wide.as_ptr()), None, flags) }
            .map_err(|e| format!("LoadLibraryExW failed ({e})"))?;
        let result = Self::create(audit, hmodule);
        if result.is_err() {
            unsafe {
                let _ = windows::Win32::Foundation::FreeLibrary(hmodule);
            }
        }
        result
    }

    #[cfg(windows)]
    fn create(
        audit: &Audit,
        hmodule: windows::Win32::Foundation::HMODULE,
    ) -> Result<DllModule, String> {
        use windows::Win32::System::LibraryLoader::GetProcAddress;
        use windows::core::PCSTR;

        // `GetProcAddress` wants a NUL-terminated name: C-string literals.
        let query_ptr =
            unsafe { GetProcAddress(hmodule, PCSTR::from_raw(c"srk_module_query".as_ptr().cast())) }
            .ok_or_else(|| format!("the DLL does not export {QUERY_SYMBOL}"))?;
        let query: SrkQueryFn = unsafe { std::mem::transmute(query_ptr) };
        let mut info = SrkModuleInfo {
            size: std::mem::size_of::<SrkModuleInfo>() as u32,
            abi_major: SRK_ABI_MAJOR,
            abi_minor: SRK_ABI_MINOR,
            id: SrkStr::empty(),
            app: SrkStr::empty(),
            permissions: 0,
            functions: std::ptr::null(),
            function_count: 0,
            _pad: 0,
        };
        // Every entry into the DLL goes through `catch_unwind`: Core must not
        // let a panic of its own (or one a module failed to catch) take the
        // game down with it.
        let queried = catch_unwind(AssertUnwindSafe(|| query(&mut info)));
        if !matches!(queried, Ok(0)) {
            return Err(format!("{QUERY_SYMBOL} failed"));
        }
        if info.size != std::mem::size_of::<SrkModuleInfo>() as u32
            || info.abi_major != SRK_ABI_MAJOR
        {
            return Err(format!(
                "ABI {}.{} is not Core's {SRK_ABI_MAJOR}.{SRK_ABI_MINOR}",
                info.abi_major, info.abi_minor
            ));
        }
        let id = unsafe { info.id.text() }
            .ok_or("the DLL declares no id")?
            .to_string();
        let app = unsafe { info.app.text() }
            .ok_or("the DLL declares no app")?
            .to_string();
        let mut permissions = Vec::new();
        for bit in 0..32u32 {
            let mask = 1u32 << bit;
            if info.permissions & mask != 0 {
                let p = SrkPermission::from_bit(mask)
                    .ok_or_else(|| format!("the DLL asks for an unknown permission (bit {bit})"))?;
                permissions.push(p);
            }
        }
        let mut functions = Vec::new();
        if info.function_count > 0 {
            if info.functions.is_null() {
                return Err("the DLL declares functions but no names".to_string());
            }
            let list =
                unsafe { std::slice::from_raw_parts(info.functions, info.function_count as usize) };
            for f in list {
                let name =
                    unsafe { f.text() }.ok_or("the DLL declares a name that is not UTF-8")?;
                functions.push(name.to_string());
            }
        }
        // What the DLL says about itself must be what the manifest says.
        let m = &audit.manifest;
        if id != m.id {
            return Err(format!("the DLL calls itself {id:?}, srk.json says {:?}", m.id));
        }
        if app != m.app {
            return Err(format!("the DLL's app is {app:?}, srk.json says {:?}", m.app));
        }
        if !same_set(&permissions, &m.permissions) {
            return Err("the DLL's permissions differ from srk.json".to_string());
        }
        if !same_set(&functions, &m.functions) {
            return Err("the DLL's functions differ from srk.json".to_string());
        }
        let state = Box::new(HostState::new());
        let host = Box::new(host_api(&state));
        let game = Box::new(game_api(&state));
        // A module that exports the second create symbol gets the game table
        // as well; one that does not is created the old way.
        let create2 = unsafe {
            GetProcAddress(hmodule, PCSTR::from_raw(c"srk_module_create2".as_ptr().cast()))
        };
        let api = match create2 {
            Some(ptr) => {
                let create: SrkCreate2Fn = unsafe { std::mem::transmute(ptr) };
                catch_unwind(AssertUnwindSafe(|| {
                    create(&*host as *const SrkHostApiV1, &*game as *const SrkGameApiV1)
                }))
                .unwrap_or(std::ptr::null_mut())
            }
            None => {
                let create_ptr = unsafe {
                    GetProcAddress(hmodule, PCSTR::from_raw(c"srk_module_create".as_ptr().cast()))
                }
                .ok_or_else(|| format!("the DLL does not export {CREATE_SYMBOL}"))?;
                let create: SrkCreateFn = unsafe { std::mem::transmute(create_ptr) };
                catch_unwind(AssertUnwindSafe(|| create(&*host as *const SrkHostApiV1)))
                    .unwrap_or(std::ptr::null_mut())
            }
        };
        if api.is_null() {
            return Err(format!("{CREATE_SYMBOL} returned no instance"));
        }
        let api_ref = unsafe { &*api };
        if api_ref.size != std::mem::size_of::<SrkModuleV1>() as u32
            || api_ref.abi_major != SRK_ABI_MAJOR
        {
            let why = format!(
                "instance ABI {}.{} is not Core's",
                api_ref.abi_major, api_ref.abi_minor
            );
            if let Some(destroy) = api_ref.destroy {
                destroy(api_ref.instance);
            }
            return Err(why);
        }
        Ok(DllModule {
            id,
            app,
            permissions,
            functions,
            sha256: audit.sha256.clone(),
            path: audit.path.clone(),
            _module: hmodule.0 as isize,
            api,
            state,
            _host: host,
            _game: game,
        })
    }

    #[cfg(not(windows))]
    pub fn load(_audit: &Audit) -> Result<DllModule, String> {
        Err("SRK modules need Windows".to_string())
    }
}

impl SrkModule for DllModule {
    fn id(&self) -> &str {
        &self.id
    }

    fn app(&self) -> &str {
        &self.app
    }

    fn permissions(&self) -> &[SrkPermission] {
        &self.permissions
    }

    fn functions(&self) -> &[String] {
        &self.functions
    }

    /// The SHA-256 of the DLL (what the manifest pinned and Core verified).
    fn sha256(&self) -> Option<&str> {
        Some(&self.sha256)
    }

    fn call(&mut self, func: &str, args: &str, ctx: &mut SrkContext<'_>) -> String {
        let api = unsafe { &*self.api };
        let Some(call) = api.call else {
            return String::new();
        };
        let prev = self.state.set(ctx);
        let out = catch_unwind(AssertUnwindSafe(|| {
            call(
                api.instance,
                func.as_ptr(),
                func.len(),
                args.as_ptr(),
                args.len(),
            )
        }))
        .unwrap_or(std::ptr::null());
        self.state.clear(prev);
        if out.is_null() {
            return String::new();
        }
        unsafe { std::ffi::CStr::from_ptr(out as *const std::ffi::c_char) }
            .to_str()
            .unwrap_or("")
            .to_string()
    }

    fn tick(&mut self, dt: f64, ctx: &mut SrkContext<'_>) {
        let api = unsafe { &*self.api };
        let Some(tick) = api.tick else {
            return;
        };
        let prev = self.state.set(ctx);
        let _ = catch_unwind(AssertUnwindSafe(|| tick(api.instance, dt)));
        self.state.clear(prev);
    }
}

impl Drop for DllModule {
    fn drop(&mut self) {
        let api = unsafe { &*self.api };
        if let Some(destroy) = api.destroy {
            let _ = catch_unwind(AssertUnwindSafe(|| destroy(api.instance)));
        }
    }
}
