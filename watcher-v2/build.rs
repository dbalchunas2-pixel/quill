fn main() {
    // AXObserver* / AXUIElement* symbols live in the ApplicationServices
    // framework (macOS only).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
    }
}
