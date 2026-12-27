//! Keeps `src/bridge/vise/abi.rs` in sync with a local VISE checkout.
//!
//! When `VISE-main/` (or `$VISE_MAIN_DIR`) is present next to the workspace,
//! the bindings are regenerated from its headers on every build, so updating
//! VISE updates the ABI without editing any source. Without a checkout the
//! committed `abi.rs` is used as is.

use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../../tools/vise-sync/src/codegen.rs"]
mod codegen;

fn main() {
    println!("cargo:rerun-if-env-changed=VISE_MAIN_DIR");
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest)
        .to_path_buf();
    let vise = std::env::var_os("VISE_MAIN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("VISE-main"));
    let out = manifest.join("src").join("bridge").join("vise").join("abi.rs");

    if !vise.join("sdk").join("include").join("vise.h").is_file() {
        return;
    }
    for header in codegen::HEADERS {
        println!("cargo:rerun-if-changed={}", vise.join(header).display());
    }
    if let Err(e) = codegen::sync(&vise, &out) {
        println!("cargo:warning=vise-sync: {e} (keeping the committed bindings)");
    }
}
