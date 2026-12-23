//! Carries the mod's DLL inside Studio, so its Mod page can install it: from
//! `SLOPCAST_DLL` when set, else the workspace's release build
//! (`cargo build --release` at the top first). Without it a release build
//! stops: nobody could install the mod from it. A debug build (tests, work
//! on the window) goes on, and its Mod page says it carries no mod.

use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_mod)");
    println!("cargo::rerun-if-env-changed=SLOPCAST_DLL");
    let dll = std::env::var_os("SLOPCAST_DLL").map_or_else(|| PathBuf::from("../target/release/slopcast.dll"), PathBuf::from);
    println!("cargo::rerun-if-changed={}", dll.display());
    if dll.is_file() {
        let dll = std::fs::canonicalize(&dll).expect("the mod's DLL path");
        println!("cargo::rustc-cfg=has_mod");
        println!("cargo::rustc-env=SLOPCAST_DLL_PATH={}", dll.display());
    } else if std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo::error=No mod to carry: {} is missing. Build it first (cargo build --release at the top), or set SLOPCAST_DLL.", dll.display());
        return;
    } else {
        println!("cargo::warning=No mod to carry: {} is missing. Build it first (cargo build --release at the top), or set SLOPCAST_DLL.", dll.display());
    }
    tauri_build::build();
}
