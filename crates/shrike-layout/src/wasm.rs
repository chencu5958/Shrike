//! C ABI for the dev page: the same layout and text metrics compiled to
//! `wasm32-unknown-unknown` and driven by hand-written JS glue in the dev
//! page's `shim.js`.
//!
//! `shrike_layout(ptr, len)` returns a 64-bit word: the low 32 bits are the
//! pointer of the result, the high 32 bits its length (free it with
//! `shrike_free`). Strings are UTF-8.

use std::alloc::{alloc, dealloc, Layout};

#[unsafe(no_mangle)]
pub extern "C" fn shrike_alloc(len: usize) -> *mut u8 {
    let len = len.max(1);
    unsafe { alloc(Layout::from_size_align(len, 1).expect("alloc")) }
}

#[unsafe(no_mangle)]
pub extern "C" fn shrike_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    unsafe { dealloc(ptr, Layout::from_size_align(len.max(1), 1).expect("layout")) };
}

/// Lay out the JSON request at `ptr..ptr + len`; see `layout::layout`.
#[unsafe(no_mangle)]
pub extern "C" fn shrike_layout(ptr: *const u8, len: usize) -> u64 {
    let request = unsafe { std::slice::from_raw_parts(ptr, len) };
    let text = match std::str::from_utf8(request) {
        Ok(s) => crate::layout::layout(s),
        Err(_) => "{\"error\":\"request is not UTF-8\"}".to_string(),
    };
    let bytes = text.into_bytes();
    let out = shrike_alloc(bytes.len());
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    ((bytes.len() as u64) << 32) | (out as usize as u64)
}

/// Width in pixels of the UTF-8 text at `ptr..ptr + len`.
#[unsafe(no_mangle)]
pub extern "C" fn shrike_measure(ptr: *const u8, len: usize, size: f32, weight: i32) -> f32 {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    match std::str::from_utf8(bytes) {
        Ok(s) => crate::layout::measure(s, size, weight),
        Err(_) => 0.0,
    }
}
