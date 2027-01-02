//! Version resources for the helper exe (`shrike_media.exe`): the Windows
//! media flyout shows `FileDescription` as the app name.

use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    let kits = PathBuf::from("C:/Program Files (x86)/Windows Kits/10/bin");
    let mut best: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(&kits) {
        for entry in entries.flatten() {
            let rc = entry.path().join("x64").join("rc.exe");
            if rc.is_file() {
                best = Some(rc);
            }
        }
    }
    best
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("shrike_media.rc");
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("icon.ico");
    let icon_line = format!("1 ICON \"{}\"
", icon.display().to_string().replace("\\", "/"));
    let res = out.join("shrike_media.res");
    let text = format!("{}{}", icon_line, r#"1 VERSIONINFO
FILEVERSION 1,0,0,0
PRODUCTVERSION 1,0,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Shrike Media"
      VALUE "ProductName", "Shrike Music"
      VALUE "FileVersion", "1.0.0.0"
      VALUE "ProductVersion", "1.0.0.0"
      VALUE "OriginalFilename", "shrike_media.exe"
      VALUE "CompanyName", "chencu5958"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#);
    if std::fs::write(&rc, text).is_err() {
        return;
    }
    let Some(rc_exe) = find_rc() else { return };
    let ok = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&rc)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}
