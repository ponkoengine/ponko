//! What a package needs from this machine, looked for before the build: a
//! missing tool is said at once, with the command that installs it, not
//! after minutes of compiling.

use super::layout::{Os, Platform};
use super::{Options, Project, WASM};
use std::path::Path;
use std::process::{Command, Stdio};

/// Fails with what to install when a program, target or SDK is missing.
/// `sealed`: the package is an app this machine seals itself.
pub fn check(
    options: &Options,
    project: &Project,
    platform: &Platform,
    host: &Platform,
    explicit: bool,
    sealed: bool,
) -> Result<(), String> {
    if let Some(program) = &options.sign
        && !is_program(program)
    {
        return Err(format!(
            "there is no signing program {} to run (--sign)",
            program.display()
        ));
    }
    if sealed && !is_program(Path::new("codesign")) {
        return Err("sealing the app needs codesign: `xcode-select --install`".into());
    }
    if platform.os == Os::Web {
        // Cargo.lock says which version of the tool the game needs.
        if !options.no_build && !project.workspace_root.join("Cargo.lock").exists() {
            super::full_metadata(options, project, WASM)?;
        }
        super::check_wasm_bindgen(&project.workspace_root)?;
    }
    if options.no_build {
        return Ok(());
    }
    if options.threads {
        check_threads_toolchain(options, project)?;
    } else if explicit {
        check_target(options, project, &platform.triple)?;
    }
    if platform.os.is_ios() && host.os == Os::Mac && std::env::var_os("SDKROOT").is_none() {
        let sdk = if platform.os == Os::Ios {
            "iphoneos"
        } else {
            "iphonesimulator"
        };
        let found = Command::new("xcrun")
            .args(["--sdk", sdk, "--show-sdk-path"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !found.is_ok_and(|s| s.success()) {
            return Err(format!(
                "building for {} needs the {sdk} SDK: install Xcode, open it once, then \
                 `sudo xcode-select -s /Applications/Xcode.app`",
                platform.triple
            ));
        }
    }
    Ok(())
}

/// The Rust standard library for `triple`: without it cargo compiles a while
/// and then fails in the first crates it can't build.
fn check_target(options: &Options, project: &Project, triple: &str) -> Result<(), String> {
    let mut rustc = super::build_rustc(options);
    rustc
        .current_dir(&project.cwd)
        .args(["--print", "target-libdir", "--target", triple]);
    let libraries = super::output(rustc, "rustc --print target-libdir")?;
    if Path::new(libraries.trim()).is_dir() {
        return Ok(());
    }
    // Cargo can compile it itself, on nightly.
    if super::flags::cargo_config(super::build_cargo(options), &project.cwd, "unstable.build-std").is_some() {
        return Ok(());
    }
    Err(format!(
        "the Rust target {triple} is not installed: run `rustup target add {triple}`"
    ))
}

/// A web build with threads compiles the standard library, on nightly.
fn check_threads_toolchain(options: &Options, project: &Project) -> Result<(), String> {
    let toolchain = super::web_threads_toolchain(super::env);
    let install = format!("run `rustup toolchain install {toolchain} --component rust-src --target {WASM}`");
    let found = super::build_rustc(options)
        .current_dir(&project.cwd)
        .args(["--print", "sysroot"])
        .stderr(Stdio::null())
        .output();
    let sysroot = match &found {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout),
        _ => return Err(format!("--threads needs the Rust toolchain {toolchain}: {install}")),
    };
    if !Path::new(sysroot.trim()).join("lib/rustlib/src/rust/library").is_dir() {
        return Err(format!(
            "--threads needs the standard library's source for {toolchain}: {install}"
        ));
    }
    Ok(())
}

/// Whether running `program` would find it: a path to a file, or a name in
/// one of `PATH`'s folders.
fn is_program(program: &Path) -> bool {
    let is_file = |path: &Path| path.is_file() || path.with_extension("exe").is_file();
    if program.components().count() > 1 {
        return is_file(program);
    }
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| is_file(&dir.join(program))))
}
