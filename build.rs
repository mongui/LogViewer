// Embeds the icon in the Windows executable (Explorer, shortcuts, taskbar).
// Linux binaries carry no icon: the .desktop file of packaging/linux is used.
fn main() {
    println!("cargo:rerun-if-changed=icons/logviewer.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("icons/logviewer.ico")
            .compile()
            .expect("failed to embed the icon in the executable");
    }
}
