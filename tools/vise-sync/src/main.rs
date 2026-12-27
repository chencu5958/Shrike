//! `vise-sync`: regenerate the Rust VISE C ABI bindings from a VISE checkout.
//!
//! ```text
//! cargo run -p vise-sync                 # sync crates/uniapi/src/bridge/vise/abi.rs
//! cargo run -p vise-sync -- --check      # exit 1 when the bindings are stale
//! cargo run -p vise-sync -- --vise D:\VISE-main --out path\to\abi.rs
//! ```

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().unwrap().parent().unwrap().to_path_buf();

    let mut vise = root.join("VISE-main");
    let mut out = root.join("crates/uniapi/src/bridge/vise/abi.rs");
    let mut check = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--vise" => vise = PathBuf::from(args.next().expect("--vise needs a directory")),
            "--out" => out = PathBuf::from(args.next().expect("--out needs a file")),
            "--check" => check = true,
            "-h" | "--help" => {
                println!("usage: vise-sync [--vise <VISE dir>] [--out <abi.rs>] [--check]");
                return;
            }
            other => {
                eprintln!("unknown argument `{other}`");
                std::process::exit(2);
            }
        }
    }

    if check {
        match vise_sync::codegen::check(&vise, &out) {
            Ok(true) => println!("up to date: {}", out.display()),
            Ok(false) => {
                eprintln!("stale: {} (run `cargo run -p vise-sync`)", out.display());
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("vise-sync: {e}");
                std::process::exit(2);
            }
        }
        return;
    }

    match vise_sync::codegen::sync(&vise, &out) {
        Ok(true) => println!("wrote {}", out.display()),
        Ok(false) => println!("unchanged: {}", out.display()),
        Err(e) => {
            eprintln!("vise-sync: {e}");
            std::process::exit(2);
        }
    }
}
