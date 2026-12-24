//! Tells rustc what the engine's code asks for with `cfg`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // How well this build is optimized, for what a slow game says.
    let optimized = std::env::var("OPT_LEVEL").unwrap_or_default();
    println!("cargo:rustc-env=PONKO_OPT_LEVEL={optimized}");
    // `cargo fuzz` builds with `--cfg fuzzing` (the `fuzz/` targets).
    println!("cargo::rustc-check-cfg=cfg(fuzzing)");
}
