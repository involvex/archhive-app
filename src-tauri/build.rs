fn main() {
    let mut attributes = tauri_build::Attributes::new();

    // Windows targets: embed the Common Controls v6 application manifest
    // through the linker for every unit of this package.
    //
    // tauri-winres (used by tauri-build) embeds the manifest into *binary*
    // targets only. A test binary without it binds `comctl32` v5, which has no
    // `TaskDialogIndirect` export, so the Windows loader aborts the process
    // with STATUS_ENTRYPOINT_NOT_FOUND before `main()` runs and every
    // `cargo test` invocation dies with exit code 0xC0000139.
    // See https://github.com/tauri-apps/tauri/pull/4383.
    //
    // NOTE: the target is read from CARGO_CFG_TARGET_OS, not `cfg(target_os)`:
    // in a build script `cfg` describes the *host*, and this package is also
    // cross-compiled to Android from Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest = std::env::current_dir()
            .expect("package root")
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed=windows-app-manifest.xml");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        // Tauri's own copy of the manifest would collide with the linker's
        // (duplicate RT_MANIFEST resource), so drop it and keep ours.
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
    }

    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
