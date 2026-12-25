use std::path::{Path, PathBuf};

#[path = "build/windows_resources.rs"]
mod windows_resources;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows || !msvc {
        return Ok(());
    }
    let icon = Path::new("../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let resources = windows_resources::compile(
        &std::fs::read(icon)?,
        &std::fs::read_to_string("build/sesame.manifest")?,
        &std::env::var("CARGO_PKG_VERSION")?,
    )?;
    let output =
        PathBuf::from(std::env::var_os("OUT_DIR").ok_or("OUT_DIR is missing")?).join("sesame.res");
    std::fs::write(&output, resources)?;
    println!("cargo:rustc-link-arg-bins={}", output.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    Ok(())
}
