//! `wasm-bindgen`, which makes the files a browser loads from a web build.
//! Its version must be the one the game's `Cargo.lock` names, so the right
//! one is fetched when the computer has another or none.

use ponko_cli::fetch;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The SHA-256 of the published archives of the version the engine uses,
/// by the target in their names. Other versions are checked against the sum
/// published beside them.
const KNOWN: (&str, [(&str, &str); 5]) = (
    "0.2.130",
    [
        (
            "aarch64-apple-darwin",
            "b90ddb9357f584b1af897d58ad77e4cce2b48fc17e2a967bc249a87f72809444",
        ),
        (
            "x86_64-apple-darwin",
            "eb209c115b7cb95832423c1aa3f4d06d6c53f63ef74fc4b6fb79ef0b2eea5f10",
        ),
        (
            "aarch64-unknown-linux-musl",
            "99ffc93ce80081b91632e2b539b782821a8f3439ab0fddc645287462b2f55d3d",
        ),
        (
            "x86_64-unknown-linux-musl",
            "9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f",
        ),
        (
            "x86_64-pc-windows-msvc",
            "844d23f1b56097549b936dd2e0d561fadebc1e8c9e985d5068b6b919654104ad",
        ),
    ],
);

/// The version of wasm-bindgen the project's `Cargo.lock` names.
pub fn locked(workspace_root: &Path) -> Option<String> {
    let lock = std::fs::read_to_string(workspace_root.join("Cargo.lock")).ok()?;
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == "name = \"wasm-bindgen\"" {
            return lines
                .next()?
                .strip_prefix("version = \"")?
                .strip_suffix('"')
                .map(str::to_string);
        }
    }
    None
}

/// The program that fits the game: the one on the `PATH`, Ponko's own copy,
/// or one fetched now.
///
/// # Errors
/// There is none for this system, or it can't be fetched.
pub fn find(workspace_root: &Path) -> Result<PathBuf, String> {
    let installed = PathBuf::from("wasm-bindgen");
    let Some(version) = locked(workspace_root) else {
        return match version_of(&installed) {
            Some(_) => Ok(installed),
            None => Err("the game's Cargo.lock names no wasm-bindgen: is this a Ponko game?".into()),
        };
    };
    if version_of(&installed).as_deref() == Some(&*version) {
        return Ok(installed);
    }
    let by_hand = format!("install it with `cargo install wasm-bindgen-cli --version {version}`");
    let target = target(std::env::consts::OS, std::env::consts::ARCH)
        .ok_or_else(|| format!("wasm-bindgen {version} isn't published for this system: {by_hand}"))?;
    let name = format!("wasm-bindgen-{version}");
    let folder = fetch::folder(&name).ok_or_else(|| format!("no home folder to keep wasm-bindgen in: {by_hand}"))?;
    let archive = format!("{name}-{target}");
    let program = folder
        .join(&archive)
        .join(format!("wasm-bindgen{}", std::env::consts::EXE_SUFFIX));
    if version_of(&program).as_deref() == Some(&*version) {
        return Ok(program);
    }
    eprintln!("ponko: fetching wasm-bindgen {version} from github.com (8 to 12 MB, once, for Ponko alone)");
    let address = format!("https://github.com/wasm-bindgen/wasm-bindgen/releases/download/{version}/{archive}.tar.gz");
    let got = sum(&version, target, &address, &folder).and_then(|sum| fetch::install(&address, &sum, &folder));
    got.map_err(|why| format!("wasm-bindgen {version} couldn't be fetched: {why}. Or {by_hand}"))?;
    match version_of(&program) {
        Some(_) => Ok(program),
        None => Err(format!("the fetched {} doesn't run here: {by_hand}", program.display())),
    }
}

/// What the archive for a system is named after.
fn target(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        // Windows on ARM runs programs for x86-64.
        ("windows", _) => "x86_64-pc-windows-msvc",
        _ => return None,
    })
}

/// The SHA-256 the archive must have.
fn sum(version: &str, target: &str, address: &str, folder: &Path) -> Result<String, String> {
    if version == KNOWN.0
        && let Some((_, sum)) = KNOWN.1.iter().find(|(t, _)| *t == target)
    {
        return Ok(sum.to_string());
    }
    let tools = folder.parent().ok_or("no folder to keep it in")?;
    std::fs::create_dir_all(tools).map_err(|e| format!("{}: {e}", tools.display()))?;
    let file = tools.join(format!("wasm-bindgen-{version}.sha256sum"));
    fetch::load(&format!("{address}.sha256sum"), &file)?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&file);
    published(&text?).ok_or_else(|| "its published SHA-256 can't be read".to_string())
}

/// The sum in a file `sha256sum` wrote: `<sum>  <file name>`.
fn published(text: &str) -> Option<String> {
    let sum = text.split_whitespace().next()?;
    (sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit())).then(|| sum.to_lowercase())
}

/// The version of the program at `path`, if it is there and runs.
fn version_of(path: &Path) -> Option<String> {
    let out = Command::new(path).arg("--version").stdin(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let version = text.strip_prefix("wasm-bindgen ")?.split_whitespace().next()?;
    out.status.success().then(|| version.to_string())
}

/// Runs `program` on the build into `dir` (as `web/build.sh` does); a
/// `debug` build keeps the names of its functions, for the browser's console.
pub fn run(program: &Path, wasm: &Path, dir: &Path, debug: bool) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    let mut command = Command::new(program);
    command.args(["--target", "web", "--no-typescript"]);
    if !debug {
        command.args(["--remove-name-section", "--remove-producers-section"]);
    }
    let status = command
        .arg("--out-dir")
        .arg(dir)
        .args(["--out-name", "game"])
        .arg(wasm)
        .status()
        .map_err(|e| format!("can't run wasm-bindgen: {e}"))?;
    if !status.success() {
        return Err(format!("wasm-bindgen failed ({status})"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locked_version_is_read_from_cargo_lock() {
        let dir = std::env::temp_dir().join(format!("ponko-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"wasm-bindgen-shared\"\nversion = \"9\"\n\n[[package]]\nname = \"wasm-bindgen\"\nversion = \"0.2.130\"\n",
        )
        .unwrap();
        assert_eq!(locked(&dir).as_deref(), Some("0.2.130"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(locked(&dir), None);
    }

    #[test]
    fn every_system_has_a_sum_for_the_engines_version() {
        let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if let Some(version) = locked(&engine) {
            assert_eq!(
                version, KNOWN.0,
                "new sums: `gh release view {version} -R wasm-bindgen/wasm-bindgen`"
            );
        }
        for (os, arch) in [
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "aarch64"),
            ("linux", "x86_64"),
            ("windows", "x86_64"),
            ("windows", "aarch64"),
        ] {
            let target = target(os, arch).unwrap();
            let (_, sum) = KNOWN.1.iter().find(|(t, _)| *t == target).unwrap();
            assert_eq!(published(&format!("{sum}  file.tar.gz\n")).as_deref(), Some(*sum));
        }
        assert_eq!(target("freebsd", "x86_64"), None);
        assert_eq!(published("<html>not found</html>"), None);
    }
}
