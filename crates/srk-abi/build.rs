//! Builds the C module in `tests/c_module.c` (written against `srk_abi.h`)
//! into a static library so `tests/c_module.rs` can link and drive it.

fn main() {
    println!("cargo:rerun-if-changed=srk_abi.h");
    println!("cargo:rerun-if-changed=tests/c_module.c");
    cc::Build::new()
        .file("tests/c_module.c")
        .warnings(true)
        .compile("srk_cmod");
}
