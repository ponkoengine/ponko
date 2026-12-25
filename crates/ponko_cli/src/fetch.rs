//! Programs of other projects that a command needs: fetched once, checked,
//! and kept in a folder for Ponko alone, so nothing else on the computer
//! changes and two games can use two versions.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

/// Where Ponko keeps the program `name` (with its version):
/// `PONKO_TOOLS_DIR`, or a folder of the person's own that programs keep
/// such things in.
pub fn folder(name: &str) -> Option<PathBuf> {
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
    Some(tools.join(name))
}

/// Loads the archive at `address`, whose SHA-256 is `sum`, and unpacks it
/// into `folder`, which is there whole or not at all.
///
/// # Errors
/// If it can't be loaded or isn't the file that was published.
pub fn install(address: &str, sum: &str, folder: &Path) -> Result<(), String> {
    let part = folder.with_file_name(format!(
        "{}.part",
        folder.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let done = unpacked(address, sum, &part).and_then(|()| {
        let _ = std::fs::remove_dir_all(folder);
        std::fs::rename(&part, folder).map_err(|e| format!("{}: {e}", folder.display()))
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    done
}

fn unpacked(address: &str, sum: &str, into: &Path) -> Result<(), String> {
    let archive = into.join(address.rsplit('/').next().unwrap_or("archive"));
    load(address, &archive)?;
    let bytes = std::fs::read(&archive).map_err(|e| e.to_string())?;
    let is: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if is != sum {
        return Err(format!("{address} isn't the file it should be (its SHA-256 is {is})"));
    }
    run(Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(into))?;
    let _ = std::fs::remove_file(&archive);
    Ok(())
}

/// Loads the file at `address` into `file`.
///
/// # Errors
/// If it can't be loaded.
pub fn load(address: &str, file: &Path) -> Result<(), String> {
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
    run(load.arg(file).arg(address))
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

/// Asks the person at the terminal `question`, unless they already said
/// `yes`; whether to do it. `Err` where nobody can answer.
///
/// # Errors
/// There is no terminal, or it can't be read.
pub fn asked(question: &str, yes: bool) -> Result<bool, String> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        return Err(question.to_string());
    }
    eprint!("{question} [Y/n] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
    Ok(["", "y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}
