//! End to end: a fresh project from `ponko new` (against this engine
//! checkout, `--path`) packages for the host with the one command
//! `ponko package`: a release build, the host's download (dmg on a Mac with
//! hdiutil, zip on Windows, tar.gz on Linux) and a passing smoke run.
//!
//! Ignored by default: it builds the engine in release, minutes on a cold
//! machine. Run it with `cargo test -p ponko_cli --test package -- --ignored`;
//! CI's "Project templates" job does. The build output goes to
//! `CARGO_TARGET_DIR` if it is set, else to `target/ponko-package-e2e`,
//! deleted afterwards.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Deletes a folder when dropped, also when the test fails.
struct Remove(PathBuf);
impl Drop for Remove {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Panics if `program` names the home folder this test runs in, or the
/// engine checkout: a download would tell players who built it.
fn assert_names_no_private_folder(program: &Path) {
    let bytes = std::fs::read(program).unwrap();
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
    for folder in [PathBuf::from(home), workspace_root()] {
        let folder = folder.to_str().unwrap().trim_start_matches(r"\\?\");
        assert!(
            !bytes.windows(folder.len()).any(|w| w == folder.as_bytes()),
            "{} names {folder}",
            program.display()
        );
    }
    // Panic messages still say which file of which library.
    let wgpu = b"/wgpu-core-";
    assert!(bytes.windows(wgpu.len()).any(|w| w == wgpu), "no source files named");
}

#[test]
fn missing_tools_are_said_before_the_build() {
    let dir = std::env::temp_dir().join(format!("ponko-package-tools-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("no-tools")).unwrap();
    let _dir = Remove(dir.clone());
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"tiny\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n\
         [dependencies]\nwasm-bindgen = { path = \"bindgen\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    // An empty stand-in: only its version in Cargo.lock counts here.
    std::fs::create_dir_all(dir.join("bindgen/src")).unwrap();
    std::fs::write(
        dir.join("bindgen/Cargo.toml"),
        "[package]\nname = \"wasm-bindgen\"\nversion = \"0.2.130\"\nedition = \"2024\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("bindgen/src/lib.rs"), "").unwrap();
    // The toolchain itself, not rustup's names for it in PATH.
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let sysroot = Command::new(rustc).args(["--print", "sysroot"]).output().unwrap();
    let sysroot = PathBuf::from(String::from_utf8(sysroot.stdout).unwrap().trim());
    let refused = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ponko"))
            .current_dir(&dir)
            .arg("package")
            .args(args)
            .env("PATH", dir.join("no-tools"))
            .env("CARGO", env!("CARGO"))
            .env(
                "RUSTC",
                sysroot
                    .join("bin")
                    .join(format!("rustc{}", std::env::consts::EXE_SUFFIX)),
            )
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .env("PONKO_TOOLS_DIR", dir.join("tools"))
            .output()
            .unwrap();
        assert!(!out.status.success());
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(!said.contains("building"), "built first: {said}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let web = refused(&["--web"]);
    assert!(
        web.contains("cargo install wasm-bindgen-cli --version 0.2.130"),
        "{web}"
    );
    // A target nobody building this engine has installed.
    let target = refused(&["--target", "riscv64gc-unknown-linux-musl"]);
    assert!(
        target.contains("rustup target add riscv64gc-unknown-linux-musl"),
        "{target}"
    );
    let sign = refused(&["--sign", "no-such-signer"]);
    assert!(sign.contains("no-such-signer"), "{sign}");
}

#[test]
#[ignore = "builds the engine in release (minutes); the templates job of scripts/checks.yml runs it"]
fn a_web_package_names_no_folder_of_the_machine_that_built_it() {
    if Command::new("wasm-bindgen").arg("--version").output().is_err() {
        eprintln!("skipped: no wasm-bindgen");
        return;
    }
    let root = workspace_root();
    let projects = std::env::temp_dir().join(format!("ponko-package-web-{}", std::process::id()));
    std::fs::create_dir_all(&projects).unwrap();
    let _projects = Remove(projects.clone());
    let (target, _target) = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => (PathBuf::from(dir), None),
        None => {
            // Not the other test's folder: it deletes its own.
            let dir = root.join("target/ponko-package-web-e2e");
            (dir.clone(), Some(Remove(dir)))
        }
    };
    let ponko = |dir: &Path, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ponko"))
            .current_dir(dir)
            .args(args)
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_BUILD_BUILD_DIR", &target)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    ponko(&projects, &["new", "web_game", "--path", root.to_str().unwrap()]);
    ponko(&projects.join("web_game"), &["package", "--web"]);
    assert_names_no_private_folder(&target.join("package/web-game-0.1.0-web/game_bg.wasm"));
}

#[test]
#[ignore = "builds the engine in release (minutes); the templates job of scripts/checks.yml runs it"]
fn a_fresh_project_packages_for_the_host_with_one_command() {
    let root = workspace_root();
    // Outside the workspace, so the project isn't taken for one of its members.
    let projects = std::env::temp_dir().join(format!("ponko-package-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&projects);
    std::fs::create_dir_all(&projects).unwrap();
    let _projects = Remove(projects.clone());
    let (target, _target) = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => (PathBuf::from(dir), None),
        None => {
            let dir = root.join("target/ponko-package-e2e");
            (dir.clone(), Some(Remove(dir)))
        }
    };

    let made = Command::new(env!("CARGO_BIN_EXE_ponko"))
        .current_dir(&projects)
        .args(["new", "fresh_game", "--path"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));

    let packaged = Command::new(env!("CARGO_BIN_EXE_ponko"))
        .current_dir(projects.join("fresh_game"))
        .arg("package")
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_BUILD_BUILD_DIR", &target)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&packaged.stdout);
    assert!(
        packaged.status.success(),
        "ponko package: {report}\n{}",
        String::from_utf8_lossy(&packaged.stderr)
    );
    assert!(report.contains("smoke run: passed"), "{report}");

    let (label, archive) = if cfg!(windows) {
        ("windows", "zip")
    } else if cfg!(target_os = "macos") {
        let dmg = Command::new("hdiutil").arg("help").output().is_ok();
        ("macos", if dmg { "dmg" } else { "zip" })
    } else {
        ("linux", "tar.gz")
    };
    let arch = std::env::consts::ARCH;
    let name = format!("fresh-game-0.1.0-{label}-{arch}");
    let out = target.join("package");
    assert!(
        out.join(format!("{name}.{archive}")).is_file(),
        "no {name}.{archive} in {report}"
    );
    let folder = out.join(&name);
    let inner = if label == "macos" {
        folder.join("fresh_game.app/Contents/Resources")
    } else {
        folder.clone()
    };
    assert_names_no_private_folder(&match label {
        "macos" => folder.join("fresh_game.app/Contents/MacOS/fresh_game"),
        "windows" => folder.join("fresh_game.exe"),
        _ => folder.join("fresh_game"),
    });
    // The assets ship in one pack, which the smoke run read them from.
    assert!(report.contains("in assets.pack"), "{report}");
    assert!(report.contains("assets cooked "), "the pack is cooked: {report}");
    for file in ["assets.pack", "THIRD-PARTY-NOTICES.txt"] {
        assert!(inner.join(file).is_file(), "{file} in {}", inner.display());
    }
    assert!(!inner.join("assets").exists(), "no loose assets/ beside the pack");
    let pack = std::fs::read(inner.join("assets.pack")).unwrap();
    let names = String::from_utf8_lossy(&pack);
    assert!(
        pack.starts_with(b"PONKOPAK") && names.contains("settings.json"),
        "the pack holds the template's settings.json"
    );
    let notices = std::fs::read_to_string(inner.join("THIRD-PARTY-NOTICES.txt")).unwrap();
    assert!(
        // The project depends on this workspace's engine, whose version the
        // tool shares.
        notices.contains(concat!("  ponko ", env!("CARGO_PKG_VERSION"), ": MIT OR Apache-2.0")),
        "the engine is in the notices: {notices}"
    );
    assert!(
        !notices.contains("  fresh_game 0.1.0"),
        "the game itself is not a third party"
    );
}
