// Embeds the icon in the Windows executable (Explorer, shortcuts, taskbar).
// Linux binaries carry no icon: the .desktop file of packaging/linux is used.
fn main() {
    println!("cargo:rerun-if-changed=icons/logviewer.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_icon();
    }
}

#[cfg(windows)]
fn embed_icon() {
    let mut res = winresource::WindowsResource::new();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        res.set_icon("icons/logviewer.ico")
            .compile()
            .expect("failed to embed the icon in the executable");
        return;
    }
    // GNU toolchain: windres fails if it gets paths with spaces, as the ones
    // winresource passes. It is run from the output folder with relative ones.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::copy("icons/logviewer.ico", out.join("logviewer.ico")).expect("icon not found");
    res.set_icon("logviewer.ico")
        .write_resource_file(out.join("resource.rc"))
        .expect("failed to write the resource file");
    let status = std::process::Command::new("windres")
        .current_dir(&out)
        .args(["resource.rc", "-O", "coff", "-o", "resource.o"])
        .status()
        .expect("windres not found");
    assert!(
        status.success(),
        "failed to embed the icon in the executable"
    );
    println!(
        "cargo:rustc-link-arg-bins={}",
        out.join("resource.o").display()
    );
}
