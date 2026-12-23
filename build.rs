//! Tells rustc what the engine's code asks for with `cfg`, and reads the DLSS
//! SDK for the feature `dlss`.

#[path = "build/dlss.rs"]
mod dlss;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/dlss.rs");
    // Feature `dlss` (experimental): declarations generated from the
    // developer's DLSS SDK (see build/dlss.rs).
    if std::env::var_os("CARGO_FEATURE_DLSS").is_some() {
        dlss::generate();
    }
    // `cargo fuzz` builds with `--cfg fuzzing` (the `fuzz/` targets).
    println!("cargo::rustc-check-cfg=cfg(fuzzing)");
}
