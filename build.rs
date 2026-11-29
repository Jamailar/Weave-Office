//! Windows only: embed the app icon and version info (VERSIONINFO) into `weave-office.exe`, so it
//! shows in Explorer, the Start menu, the taskbar, Alt-Tab and the installer's shortcuts.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, so a
//! cross-compile still links, unless `WEAVE_REQUIRE_WINRES=1` turns it into an error (release
//! builds set it: see `scripts/build-windows-app.py`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app-icon/weave-office.ico");
    println!("cargo:rerun-if-env-changed=WEAVE_REQUIRE_WINRES");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app-icon/weave-office.ico")
        .set("ProductName", "Weave Office")
        .set("FileDescription", "Weave Office")
        .set("LegalCopyright", "Copyright (c) Weave Office contributors. MIT License.")
        .set("OriginalFilename", "weave-office.exe")
        .set("InternalName", "weave-office");
    // Native GNU windres re-quotes winresource's absolute -I argument when it
    // launches its preprocessor, splitting checkout paths that contain spaces.
    // This resource script needs no includes; Cargo runs us in the package root.
    let result = if cfg!(windows)
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
        && std::env::var_os("HOST") == std::env::var_os("TARGET")
    {
        compile_native_gnu(&res)
    } else {
        res.compile()
    };
    if let Err(e) = result {
        if std::env::var_os("WEAVE_REQUIRE_WINRES").is_some() {
            eprintln!("embedding Windows resources failed: {e}");
            std::process::exit(1);
        }
        println!("cargo:warning=weave-office.exe built without icon/version resources: {e}");
    }
}

fn compile_native_gnu(res: &winresource::WindowsResource) -> std::io::Result<()> {
    use std::{env, io, path::PathBuf, process::Command};

    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR missing"))?);
    let script = out.join("weave-office.rc");
    let object = out.join("weave-office-res.o");
    res.write_resource_file(&script)?;
    let mut windres = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
    match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => windres.args(["--target", "pe-x86-64"]),
        Ok("x86") => windres.args(["--target", "pe-i386"]),
        _ => &mut windres,
    };
    let status = windres.args(["--output-format", "coff", "--input"]).arg(script).arg("--output").arg(&object).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("windres failed: {status}")));
    }
    println!("cargo:rustc-link-arg-bin=weave-office={}", object.display());
    Ok(())
}
