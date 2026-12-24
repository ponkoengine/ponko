//! The program that builds the patches: `dx`, the command of the Dioxus
//! project. It is only a program, no library, so it is started; a copy for
//! Ponko alone is fetched once if there is none.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

/// The version whose patches the engine's `subsecond` reads.
const VERSION: &str = "0.7.10";

/// What the Dioxus project publishes for each system, with the SHA-256 of
/// the file.
const FILES: [(&str, &str, &str, &str); 6] = [
    (
        "macos",
        "aarch64",
        "dx-aarch64-apple-darwin.tar.gz",
        "342c92bc33dca60dadd725ed5e249923f049ae2e1e50b7477f4968d56695b425",
    ),
    (
        "macos",
        "x86_64",
        "dx-x86_64-apple-darwin.tar.gz",
        "e3edbba285fa23a834aa7ceb558c9d8088cb3fbdcb48fb8c619532ed4d91cab7",
    ),
    (
        "linux",
        "aarch64",
        "dx-aarch64-unknown-linux-gnu.tar.gz",
        "8f1a17d3218700ffbe15e6540d936a178b2556fc801121a31082e3ba4ab9ef55",
    ),
    (
        "linux",
        "x86_64",
        "dx-x86_64-unknown-linux-gnu.tar.gz",
        "4363e4ed2a3f1eb7f4d38d2d59aed59ce43271c44c16b425e92c89a64761fbe7",
    ),
    (
        "windows",
        "aarch64",
        "dx-aarch64-pc-windows-msvc.zip",
        "77e807cc7e5e036b3283186efd13fc2c2501f085ef93aaf817fd1728392f29a3",
    ),
    (
        "windows",
        "x86_64",
        "dx-x86_64-pc-windows-msvc.zip",
        "45eb4f87b7f86fdba8508ee7e0ef1f9e13cf8f2ffcc6a2d5858d0e8ea7dd1531",
    ),
];

/// The question before it is fetched.
pub const QUESTION: &str = "Changing code while the game runs needs a helper: dx 0.7.10 of the Dioxus project \
                            (30 MB from github.com, kept for Ponko alone). Get it now?";

/// The `dx` to use: `PONKO_DX`, Ponko's own copy, or one on the `path` that
/// has the right version (another program is called `dx` too).
pub fn find(path: &[PathBuf]) -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("PONKO_DX") {
        return Some(named.into());
    }
    let name = format!("dx{}", std::env::consts::EXE_SUFFIX);
    let own = folder().map(|folder| folder.join(&name)).filter(|file| file.is_file());
    own.or_else(|| path.iter().map(|folder| folder.join(&name)).find(|file| fits(file)))
}

fn fits(file: &Path) -> bool {
    let version = || Command::new(file).arg("--version").stdin(Stdio::null()).output().ok();
    file.is_file()
        && version().is_some_and(|out| {
            let text = String::from_utf8_lossy(&out.stdout);
            text.starts_with(&format!("dioxus {VERSION} "))
        })
}

/// Where Ponko keeps its copy: `PONKO_TOOLS_DIR`, or a folder of the person's
/// own that programs keep such things in.
fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let tools = var("PONKO_TOOLS_DIR").or_else(|| {
        let base = if cfg!(windows) {
            var("LOCALAPPDATA")
        } else if cfg!(target_os = "macos") {
            std::env::home_dir().map(|home| home.join("Library/Application Support"))
        } else {
            var("XDG_DATA_HOME").or_else(|| Some(std::env::home_dir()?.join(".local/share")))
        };
        Some(base?.join("ponko").join("tools"))
    })?;
    Some(tools.join(format!("dx-{VERSION}")))
}

/// Fetches `dx` into [`folder`]; where it is then.
///
/// # Errors
/// If there is none for this system, or it can't be loaded or isn't the file
/// that was published.
pub fn install() -> Result<PathBuf, String> {
    let by_hand = format!("install it with `cargo install dioxus-cli@{VERSION}`, which takes some minutes");
    let here = (std::env::consts::OS, std::env::consts::ARCH);
    let Some((_, _, name, sum)) = FILES.iter().find(|(os, arch, ..)| (*os, *arch) == here) else {
        return Err(format!(
            "the Dioxus project has no dx for {} {}: {by_hand}",
            here.0, here.1
        ));
    };
    let folder = folder().ok_or_else(|| format!("no home folder to keep dx in: {by_hand}"))?;
    let part = folder.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let done = fetch(name, sum, &part).and_then(|()| {
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::rename(&part, &folder).map_err(|e| format!("{}: {e}", folder.display()))
    });
    if let Err(why) = done {
        let _ = std::fs::remove_dir_all(&part);
        return Err(format!("dx couldn't be fetched: {why}. Or {by_hand}"));
    }
    Ok(folder.join(format!("dx{}", std::env::consts::EXE_SUFFIX)))
}

fn fetch(name: &str, sum: &str, into: &Path) -> Result<(), String> {
    let address = format!("https://github.com/DioxusLabs/dioxus/releases/download/v{VERSION}/{name}");
    let archive = into.join(name);
    // Both programs come with every system Ponko's tools run on.
    let mut load = Command::new("curl");
    load.args([
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--output",
    ]);
    run(load.arg(&archive).arg(&address))?;
    let bytes = std::fs::read(&archive).map_err(|e| e.to_string())?;
    let is: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if is != sum {
        return Err(format!("{address} isn't the file it should be (its SHA-256 is {is})"));
    }
    run(Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(into))?;
    let _ = std::fs::remove_file(&archive);
    Ok(())
}

fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {name}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("{name}: {}", String::from_utf8_lossy(&out.stderr).trim()))
}
