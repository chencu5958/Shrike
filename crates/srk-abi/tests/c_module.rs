//! A module written in C against `srk_abi.h`: the header's structs line up
//! with the Rust ones, and a C module can be queried, created, called and
//! ticked through the same ABI Core uses.

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::mem::{offset_of, size_of};
use std::ptr;

use srk_abi::*;

#[link(name = "srk_cmod", kind = "static")]
unsafe extern "C" {
    fn srk_module_query(out: *mut SrkModuleInfo) -> i32;
    fn srk_module_create(host: *const SrkHostApiV1) -> *mut SrkModuleV1;
    fn srk_module_create2(
        host: *const SrkHostApiV1,
        game: *const SrkGameApiV1,
    ) -> *mut SrkModuleV1;
}

#[derive(Default)]
struct Host {
    logs: RefCell<Vec<String>>,
    frames: RefCell<Vec<(u32, u32, usize)>>,
    keys: RefCell<Vec<u32>>,
    app: RefCell<Option<&'static CStr>>,
}

unsafe fn view<'a>(data: *const u8, len: usize) -> &'a str {
    if data.is_null() {
        return "";
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).unwrap_or("")
}

extern "C" fn h_log(ctx: *mut c_void, msg: *const u8, len: usize) {
    let host = unsafe { &*(ctx as *const Host) };
    let text = unsafe { view(msg, len) }.to_string();
    host.logs.borrow_mut().push(text);
}

extern "C" fn h_present(ctx: *mut c_void, w: u32, h: u32, rgba: *const u8, len: usize) -> i32 {
    let host = unsafe { &*(ctx as *const Host) };
    if rgba.is_null() {
        return 0;
    }
    host.frames.borrow_mut().push((w, h, len));
    1
}

extern "C" fn h_draw(_: *mut c_void, _: f32, _: f32, _: f32, _: f32, _: f32) -> i32 {
    0
}

extern "C" fn h_held_keys(ctx: *mut c_void, out: *mut u32, cap: u32) -> u32 {
    let host = unsafe { &*(ctx as *const Host) };
    let keys = host.keys.borrow();
    let n = keys.len().min(cap as usize);
    for (i, k) in keys.iter().take(n).enumerate() {
        unsafe { *out.add(i) = *k };
    }
    n as u32
}

extern "C" fn h_resolve_asset(_: *mut c_void, _: *const u8, _: usize) -> *const u8 {
    ptr::null()
}

extern "C" fn h_now(_: *mut c_void) -> f64 {
    1.5
}

extern "C" fn h_paused(_: *mut c_void) -> i32 {
    0
}

extern "C" fn h_frame_gen(_: *mut c_void) -> u64 {
    7
}

extern "C" fn h_frame_uploaded(_: *mut c_void) -> u64 {
    5
}

extern "C" fn h_active_app(ctx: *mut c_void) -> *const u8 {
    let host = unsafe { &*(ctx as *const Host) };
    match *host.app.borrow() {
        Some(app) => app.as_ptr().cast(),
        None => ptr::null(),
    }
}

extern "C" fn h_sound_open(_: *mut c_void, _: *const u8, _: usize, _: *const u8, _: usize) -> f64 {
    -1.0
}

extern "C" fn h_sound_control(_: *mut c_void, _: u32) -> i32 {
    0
}

extern "C" fn h_sound_state(_: *mut c_void, _: *mut i32, _: *mut f64, _: *mut f64) {}

/// The game side the C module reaches through the game table.
#[derive(Default)]
struct Game {
    /// Every native call: (hash, argument slots).
    calls: RefCell<Vec<(u64, Vec<u64>)>>,
}

extern "C" fn g_native_hash(ctx: *mut c_void, name: *const u8, len: usize) -> u64 {
    let _ = ctx;
    if unsafe { view(name, len) } == "PLAYER::GET_PLAYER_PED" {
        0x2DFE_46C8_D8A0_DAA1
    } else {
        0
    }
}

extern "C" fn g_native(
    ctx: *mut c_void,
    hash: u64,
    args: *const u64,
    argc: u32,
    returns: *mut u64,
) -> i32 {
    let game = unsafe { &*(ctx as *const Game) };
    let args: Vec<u64> = if args.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(args, argc as usize) }.to_vec()
    };
    game.calls.borrow_mut().push((hash, args.clone()));
    if hash != 0x2DFE_46C8_D8A0_DAA1 {
        return SRK_NATIVE_NOT_FOUND;
    }
    let sum: u64 = args.iter().sum();
    unsafe {
        *returns.add(0) = sum;
        *returns.add(1) = 77;
        *returns.add(2) = 0;
        *returns.add(3) = 0;
    }
    SRK_NATIVE_OK
}

#[test]
fn a_c_module_written_against_the_header_works() {
    // The Rust structs have the sizes and offsets the header's C structs
    // have (the C module checks its own with sizeof/offsetof before it
    // starts and refuses the host on any mismatch).
    assert_eq!(size_of::<SrkStr>(), 16);
    assert_eq!(size_of::<SrkModuleInfo>(), 72);
    assert_eq!(offset_of!(SrkModuleInfo, id), 16);
    assert_eq!(offset_of!(SrkModuleInfo, functions), 56);
    assert_eq!(size_of::<SrkHostApiV1>(), 152);
    assert_eq!(offset_of!(SrkHostApiV1, ctx), 16);
    assert_eq!(offset_of!(SrkHostApiV1, log), 24);
    assert_eq!(offset_of!(SrkHostApiV1, sound_state), 120);
    assert_eq!(offset_of!(SrkHostApiV1, radio_station_add), 128);
    assert_eq!(offset_of!(SrkHostApiV1, radio_station_remove), 136);
    assert_eq!(offset_of!(SrkHostApiV1, radio_tile_set), 144);
    assert_eq!(size_of::<SrkModuleV1>(), 48);
    assert_eq!(offset_of!(SrkModuleV1, instance), 16);
    assert_eq!(offset_of!(SrkModuleV1, tick), 32);
    assert_eq!(size_of::<SrkGameApiV1>(), 40);
    assert_eq!(offset_of!(SrkGameApiV1, ctx), 16);
    assert_eq!(offset_of!(SrkGameApiV1, native), 24);
    assert_eq!(offset_of!(SrkGameApiV1, native_hash), 32);

    let mut info = SrkModuleInfo {
        size: size_of::<SrkModuleInfo>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        id: SrkStr::empty(),
        app: SrkStr::empty(),
        permissions: 0,
        functions: ptr::null(),
        function_count: 0,
        _pad: 0,
    };
    assert_eq!(unsafe { srk_module_query(&mut info) }, 0);
    assert_eq!(unsafe { info.id.text() }, Some("cmod"));
    assert_eq!(unsafe { info.app.text() }, Some("cmodapp"));
    assert_eq!(
        info.permissions,
        SRK_PERM_SCREEN
            | SRK_PERM_INPUT
            | SRK_PERM_LOG
            | SRK_PERM_TICK
            | SRK_PERM_NATIVE
    );
    let funcs = unsafe { std::slice::from_raw_parts(info.functions, info.function_count as usize) };
    let names: Vec<&str> = funcs.iter().map(|f| unsafe { f.text().unwrap() }).collect();
    assert_eq!(names, ["ping", "info", "present", "log", "keys", "native"]);

    let host = Host::default();
    *host.keys.borrow_mut() = vec![0x26, 0x57];
    *host.app.borrow_mut() = Some(c"cmodapp");
    let api = SrkHostApiV1 {
        size: size_of::<SrkHostApiV1>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        ctx: &host as *const Host as *mut c_void,
        log: Some(h_log),
        present: Some(h_present),
        draw: Some(h_draw),
        held_keys: Some(h_held_keys),
        resolve_asset: Some(h_resolve_asset),
        now: Some(h_now),
        paused: Some(h_paused),
        frame_gen: Some(h_frame_gen),
        frame_uploaded: Some(h_frame_uploaded),
        active_app: Some(h_active_app),
        sound_open: Some(h_sound_open),
        sound_control: Some(h_sound_control),
        sound_state: Some(h_sound_state),
        radio_station_add: None,
        radio_station_remove: None,
        radio_tile_set: None,
    };
    let module = unsafe { srk_module_create(&api) };
    assert!(
        !module.is_null(),
        "the C module refused the host (layout or ABI check failed)"
    );
    let module = unsafe { &*module };
    assert_eq!(module.size, size_of::<SrkModuleV1>() as u32);
    assert_eq!(module.abi_major, SRK_ABI_MAJOR);
    let call = module.call.unwrap();
    let call_str = |name: &str, args: &str| -> String {
        let out = call(
            module.instance,
            name.as_ptr(),
            name.len(),
            args.as_ptr(),
            args.len(),
        );
        assert!(!out.is_null());
        unsafe { CStr::from_ptr(out as *const c_char) }
            .to_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(call_str("ping", "[]"), "{\"ok\":true}");
    assert_eq!(
        call_str("info", "[]"),
        "{\"now\":1.50,\"paused\":0,\"gen\":7,\"uploaded\":5,\"app\":\"cmodapp\",\"ticks\":0}"
    );
    assert_eq!(call_str("keys", "[]"), "38,87");
    assert_eq!(call_str("present", "[]"), "1");
    assert_eq!(*host.frames.borrow(), vec![(2, 2, 16)]);
    assert_eq!(call_str("log", "[]"), "");
    (module.tick.unwrap())(module.instance, 0.016);
    (module.tick.unwrap())(module.instance, 0.016);
    assert!(call_str("info", "[]").contains("\"ticks\":2"));
    assert_eq!(host.logs.borrow().as_slice(), ["ping from C", "logged from C"]);
    (module.destroy.unwrap())(module.instance);
    assert_eq!(host.logs.borrow().last().unwrap(), "destroyed");

    // The game table: created the old way (no game) the module says so, with
    // the table it resolves a name and calls a native with slot arguments.
    let no_game = unsafe { srk_module_create(&api) };
    assert!(!no_game.is_null());
    let no_game = unsafe { &*no_game };
    let out = (no_game.call.unwrap())(
        no_game.instance,
        "native".as_ptr(),
        6,
        "[]".as_ptr(),
        2,
    );
    assert_eq!(
        unsafe { CStr::from_ptr(out as *const c_char) }.to_str().unwrap(),
        "{\"error\":\"no game table\"}"
    );
    (no_game.destroy.unwrap())(no_game.instance);

    let game = Game::default();
    let table = SrkGameApiV1 {
        size: size_of::<SrkGameApiV1>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        ctx: &game as *const Game as *mut c_void,
        native: Some(g_native),
        native_hash: Some(g_native_hash),
    };
    let module = unsafe { srk_module_create2(&api, &table) };
    assert!(!module.is_null(), "the C module refused the game table");
    let module = unsafe { &*module };
    let out = (module.call.unwrap())(
        module.instance,
        "native".as_ptr(),
        6,
        "[]".as_ptr(),
        2,
    );
    assert_eq!(
        unsafe { CStr::from_ptr(out as *const c_char) }.to_str().unwrap(),
        "{\"status\":0,\"hash\":\"0x2DFE46C8D8A0DAA1\",\"ret0\":26214,\"ret1\":77,\"ret2\":0,\"ret3\":0}"
    );
    assert_eq!(
        *game.calls.borrow(),
        vec![(0x2DFE_46C8_D8A0_DAA1, vec![0x1111, 0x2222, 0x3333])]
    );
    (module.destroy.unwrap())(module.instance);
}
