// Incrusta el icono en el ejecutable de Windows (Explorador, accesos
// directos, barra de tareas). En Linux los binarios no llevan icono: se usa
// el .desktop de packaging/linux.
fn main() {
    println!("cargo:rerun-if-changed=icons/logviewer.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("icons/logviewer.ico")
            .compile()
            .expect("no se pudo incrustar el icono en el ejecutable");
    }
}
