fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // cpal names functions that macOS has had since 14.2, for recording other apps, and
    // bintmp does not call them. Without this it would not start on an older one.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo::rustc-link-arg-bins=-Wl,-weak_framework,CoreAudio");
    }
}
