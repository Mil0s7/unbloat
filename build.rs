// Wbudowuje ikonę w plik .exe, żeby było ją widać w Eksploratorze.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .compile()
            .expect("nie udało się dodać ikony");
    }
}
