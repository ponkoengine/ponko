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
        super::bindgen::find(&project.workspace_root)?;
    }
    if options.no_build {
        return Ok(());
    }
    if (options.threads || explicit)
        && let Some(missing) = missing(options, project, &platform.triple)?
    {
        return Err(missing.to_string());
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

/// What a build for the web needs (see [`check`]); what is missing of Rust
/// is added if the person wants it, or said `yes` already.
pub fn check_web(options: &Options, project: &Project, yes: bool) -> Result<(), String> {
    if let Some(missing) = missing(options, project, WASM)? {
        let question = format!("{}. Add it now with `{}`?", missing.why, missing.command());
        let add = ponko_cli::fetch::asked(&question, yes).map_err(|why| format!("{why} Say so with --yes."))?;
        if !add {
            return Err(missing.to_string());
        }
        let status = Command::new("rustup").args(&missing.rustup).status();
        if !status.is_ok_and(|s| s.success()) {
            return Err(format!("`{}` failed", missing.command()));
        }
    }
    // Cargo.lock says which version of wasm-bindgen the game needs.
    if !project.workspace_root.join("Cargo.lock").exists() {
        super::full_metadata(options, project, WASM)?;
    }
    Ok(())
}

/// A part of Rust that isn't installed.
struct Missing {
    why: String,
    /// The arguments for `rustup` that install it.
    rustup: Vec<String>,
}

impl Missing {
    fn command(&self) -> String {
        format!("rustup {}", self.rustup.join(" "))
    }
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: run `{}`", self.why, self.command())
    }
}

/// What a build for `triple` lacks of Rust.
fn missing(options: &Options, project: &Project, triple: &str) -> Result<Option<Missing>, String> {
    if options.threads {
        return Ok(missing_for_threads(options, project));
    }
    // Without the standard library cargo compiles a while and then fails in
    // the first crates it can't build.
    let mut rustc = super::build_rustc(options);
    rustc
        .current_dir(&project.cwd)
        .args(["--print", "target-libdir", "--target", triple]);
    let libraries = super::output(rustc, "rustc --print target-libdir")?;
    if Path::new(libraries.trim()).is_dir() {
        return Ok(None);
    }
    // Cargo can compile it itself, on nightly.
    if super::flags::cargo_config(super::build_cargo(options), &project.cwd, "unstable.build-std").is_some() {
        return Ok(None);
    }
    Ok(Some(Missing {
        why: format!("the Rust target {triple} is not installed"),
        rustup: ["target", "add", triple].map(str::to_string).to_vec(),
    }))
}

/// A web build with threads compiles the standard library, on nightly.
fn missing_for_threads(options: &Options, project: &Project) -> Option<Missing> {
    let toolchain = super::web_threads_toolchain(super::env);
    let found = super::build_rustc(options)
        .current_dir(&project.cwd)
        .args(["--print", "sysroot"])
        .stderr(Stdio::null())
        .output();
    let why = match &found {
        Ok(out) if out.status.success() => {
            let sysroot = String::from_utf8_lossy(&out.stdout);
            if Path::new(sysroot.trim()).join("lib/rustlib/src/rust/library").is_dir() {
                return None;
            }
            format!("--threads needs the standard library's source for {toolchain}")
        }
        _ => format!("--threads needs the Rust toolchain {toolchain}"),
    };
    let rustup = [
        "toolchain",
        "install",
        &toolchain,
        "--component",
        "rust-src",
        "--target",
        WASM,
    ];
    Some(Missing {
        why,
        rustup: rustup.map(str::to_string).to_vec(),
    })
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
