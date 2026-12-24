//! The compiler flags `ponko package` adds to a build, beside the game's own:
//! `--remap-path-prefix`, so a download doesn't name the account and the
//! folders it was built in, and what a web build with threads needs.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The short names the build machine's folders get in the program (panic
/// messages, debug info). A longer folder wins over one it is inside of.
#[derive(Debug, Default)]
pub struct Folders(Vec<(PathBuf, String)>);

impl Folders {
    /// Adds `path` as `name`, also under its real path when it is a link.
    pub fn add(&mut self, path: &Path, name: &str) {
        for path in [Some(path.to_path_buf()), real(path)].into_iter().flatten() {
            // Not the root, and nothing relative.
            if path.is_absolute() && path.parent().is_some() && !self.0.iter().any(|(p, _)| *p == path) {
                self.0.push((path, name.to_string()));
            }
        }
    }

    /// Adds the folder of every local crate in `metadata` (`cargo metadata`)
    /// under the crate's name: an engine checkout, a crate beside the game.
    pub fn add_local_crates(&mut self, metadata: &Value) {
        for p in metadata["packages"].as_array().into_iter().flatten() {
            if p["source"].is_null()
                && let (Some(name), Some(manifest)) = (p["name"].as_str(), p["manifest_path"].as_str())
                && let Some(dir) = Path::new(manifest).parent()
            {
                self.add(dir, &format!("/{name}"));
            }
        }
    }

    /// The rustc arguments. The last prefix that fits a path is the one rustc
    /// uses, so the longest come last.
    pub fn remap_args(mut self) -> Vec<String> {
        self.0.sort_by_key(|(p, _)| p.components().count());
        self.0
            .iter()
            .filter_map(|(path, name)| Some(format!("--remap-path-prefix={}={name}", path.to_str()?)))
            .collect()
    }
}

/// The path with its links followed (without Windows' `\\?\`).
fn real(path: &Path) -> Option<PathBuf> {
    let full = path.canonicalize().ok()?;
    Some(match full.to_str().and_then(|t| t.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => full,
    })
}

/// The player-visible home folder of this account.
pub fn home(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|h| h.is_absolute() && h.parent().is_some())
}

/// How often `bytes` name a file in `folder`.
pub fn mentions(bytes: &[u8], folder: &Path) -> usize {
    let Some(folder) = folder.to_str().map(|f| f.trim_end_matches(['/', '\\'])) else {
        return 0;
    };
    let folder = folder.as_bytes();
    if folder.is_empty() {
        return 0;
    }
    bytes
        .windows(folder.len() + 1)
        .filter(|w| w.starts_with(folder) && matches!(w[folder.len()], b'/' | b'\\'))
        .count()
}

/// How a build is given extra flags without losing the game's own.
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    /// An environment variable for cargo.
    Env(&'static str, String),
    /// A `--config` argument for cargo.
    Config(String),
}

impl Added {
    pub fn apply(&self, cmd: &mut Command) {
        match self {
            Added::Env(name, value) => cmd.env(name, value),
            Added::Config(value) => cmd.args(["--config", value]),
        };
    }
}

/// Where `ours` go so that cargo uses them with the game's own flags. Cargo
/// reads the first of `CARGO_ENCODED_RUSTFLAGS`, `RUSTFLAGS`, the matching
/// `target.*.rustflags` and `build.rustflags` that is set, and joins only
/// the `target` ones: so ours join the variable that is set, else they are a
/// `target` entry that fits every platform and carry the `build` ones, which
/// cargo would skip. `config` reads a key of cargo's configuration.
pub fn add(
    ours: &[String],
    triple: &str,
    env: &dyn Fn(&str) -> Option<String>,
    config: &dyn Fn(&str) -> Option<Value>,
) -> Added {
    const ENCODED: &str = "CARGO_ENCODED_RUSTFLAGS";
    let set = |name: &str| env(name).filter(|v| !v.trim().is_empty());
    let mut all = ours.to_vec();
    if let Some(theirs) = set(ENCODED) {
        all.extend(theirs.split('\x1f').map(str::to_string));
        return Added::Env(ENCODED, all.join("\x1f"));
    }
    if let Some(theirs) = set("RUSTFLAGS") {
        all.extend(theirs.split_whitespace().map(str::to_string));
        return Added::Env(ENCODED, all.join("\x1f"));
    }
    if config(&format!("target.{triple}.rustflags")).is_none() {
        match config("build.rustflags") {
            Some(Value::String(theirs)) => all.extend(theirs.split_whitespace().map(str::to_string)),
            Some(Value::Array(theirs)) => all.extend(theirs.iter().filter_map(Value::as_str).map(str::to_string)),
            _ => {}
        }
    }
    let list: Vec<String> = all.iter().map(|f| crate::new::toml_string(f)).collect();
    Added::Config(format!("target.'cfg(all())'.rustflags=[{}]", list.join(",")))
}

/// A key of cargo's configuration (`.cargo/config.toml` files and
/// variables) for a build started in `cwd`; `None` when it isn't set.
/// `cargo config` is still marked unstable, which the variable allows on a
/// stable toolchain, as rust-analyzer does.
pub fn cargo_config(mut cargo: Command, cwd: &Path, key: &str) -> Option<Value> {
    let out = cargo
        .current_dir(cwd)
        .env("RUSTC_BOOTSTRAP", "1")
        .args(["-Zunstable-options", "config", "get", "--format", "json-value", key])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| serde_json::from_slice(&out.stdout).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_flags_keep_the_games_own_wherever_cargo_reads_them() {
        let ours = ["--remap-path-prefix=/home/me/my games=~".to_string()];
        let none = |_: &str| None;
        let flags = |env: &dyn Fn(&str) -> Option<String>, config: &dyn Fn(&str) -> Option<Value>| {
            add(&ours, "x86_64-unknown-linux-gnu", env, config)
        };
        let config = |list: &str| {
            Added::Config(format!(
                "target.'cfg(all())'.rustflags=[\"--remap-path-prefix=/home/me/my games=~\"{list}]"
            ))
        };
        assert_eq!(flags(&none, &|_| None), config(""));
        // `build.rustflags`, which cargo skips beside a `target` entry.
        let build = |k: &str| (k == "build.rustflags").then(|| serde_json::json!(["--cfg", "a"]));
        assert_eq!(flags(&none, &build), config(",\"--cfg\",\"a\""));
        // With flags for the target, cargo skips `build.rustflags`: so do we.
        assert_eq!(flags(&none, &|_| Some(serde_json::json!("--cfg a"))), config(""));
        for (name, value) in [("RUSTFLAGS", "--cfg a"), ("CARGO_ENCODED_RUSTFLAGS", "--cfg\x1fa")] {
            let env = |k: &str| (k == name).then(|| value.to_string());
            assert_eq!(
                flags(&env, &build),
                Added::Env("CARGO_ENCODED_RUSTFLAGS", format!("{}\x1f--cfg\x1fa", ours[0]))
            );
        }
    }

    #[test]
    fn the_innermost_folder_names_a_path() {
        let mut folders = Folders::default();
        folders.add(Path::new("/home/me/code/engine"), "/engine");
        folders.add(Path::new("/home/me"), "~");
        folders.add(Path::new("/home/me/.cargo"), "/cargo");
        folders.add(Path::new("/"), "no");
        assert_eq!(
            folders.remap_args(),
            [
                "--remap-path-prefix=/home/me=~",
                "--remap-path-prefix=/home/me/.cargo=/cargo",
                "--remap-path-prefix=/home/me/code/engine=/engine",
            ]
        );
        let text = b"at /home/me/x.rs, /home/me2/y.rs, /home/me";
        assert_eq!(mentions(text, Path::new("/home/me/")), 1);
    }
}
